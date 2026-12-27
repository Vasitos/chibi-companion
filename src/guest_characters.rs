//! Characters borrowed from the app itself or the extension store while a linked friend uses one that is
//! not installed here. They live outside `characters/`, so they never show up as installed,
//! and are deleted as soon as no friend on screen needs them.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::character::{extract_bundled_character, load_manifest, CharacterEntry};
use crate::chibipack::validate_id;
use crate::extensions::{install_extension, load_catalog, OFFICIAL_CATALOG_URL};

const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

type Fetch = fn(&str, &[String], &Path) -> Option<CharacterEntry>;

enum State {
    Downloading(Receiver<Option<CharacterEntry>>),
    Ready(CharacterEntry),
    Unavailable(Instant),
}

struct Guest {
    dir: PathBuf,
    state: State,
}

pub struct GuestCharacters {
    root: PathBuf,
    guests: HashMap<String, Guest>,
    downloads: u32,
    fetch: Fetch,
}

impl GuestCharacters {
    /// `root` belongs to this type: whatever a crashed session left there is deleted.
    pub fn new(root: PathBuf) -> Self {
        Self::with_fetch(root, fetch)
    }

    fn with_fetch(root: PathBuf, fetch: Fetch) -> Self {
        let _ = fs::remove_dir_all(&root);
        Self {
            root,
            guests: HashMap::new(),
            downloads: 0,
            fetch,
        }
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.guests.keys().map(String::as_str)
    }

    /// True once `char_id` was checked against bundled packs and extension catalogs and
    /// is not publicly available (meaning it is a private custom pack on the friend's PC).
    pub fn is_unavailable(&self, char_id: &str) -> bool {
        let id = char_id.to_ascii_lowercase();
        matches!(
            self.guests.get(&id),
            Some(Guest {
                state: State::Unavailable(_),
                ..
            })
        )
    }

    /// The borrowed character once downloaded. The first call starts the download.
    pub fn get(&mut self, char_id: &str, repos: &[String]) -> Option<&CharacterEntry> {
        // The id comes from the friend and becomes a folder name.
        validate_id(char_id).ok()?;
        let id = char_id.to_ascii_lowercase();
        if matches!(self.guests.get(&id), Some(Guest { state: State::Unavailable(t), .. }) if t.elapsed() >= RETRY_AFTER)
        {
            self.guests.remove(&id);
        }
        if !self.guests.contains_key(&id) {
            let guest = self.download(&id, repos.to_vec());
            self.guests.insert(id.clone(), guest);
        }
        let guest = self.guests.get_mut(&id)?;
        if let State::Downloading(rx) = &guest.state {
            match rx.try_recv() {
                Ok(Some(entry)) => guest.state = State::Ready(entry),
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    guest.state = State::Unavailable(Instant::now())
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        match &guest.state {
            State::Ready(entry) => Some(entry),
            _ => None,
        }
    }

    fn download(&mut self, id: &str, repos: Vec<String>) -> Guest {
        self.downloads += 1;
        let dir = self.root.join(format!("{id}.{}", self.downloads));
        let (tx, rx) = channel();
        let (id, target, fetch) = (id.to_string(), dir.clone(), self.fetch);
        let _ = std::thread::Builder::new()
            .name("chibi-guest".to_string())
            .spawn(move || {
                let found = fetch(&id, &repos, &target);
                let failed = found.is_none();
                // Nobody is waiting any more when the friend left during the download.
                if tx.send(found).is_err() || failed {
                    let _ = fs::remove_dir_all(&target);
                }
            });
        Guest {
            dir,
            state: State::Downloading(rx),
        }
    }

    /// Deletes every borrowed character whose id is not in `needed`.
    pub fn keep_only(&mut self, needed: &[String]) {
        self.guests.retain(|id, guest| {
            let keep = needed.iter().any(|n| n.eq_ignore_ascii_case(id));
            if !keep {
                // Disconnect first, so a download still running cleans up after itself.
                guest.state = State::Unavailable(Instant::now());
                let _ = fs::remove_dir_all(&guest.dir);
            }
            keep
        });
    }
}

impl Drop for GuestCharacters {
    fn drop(&mut self) {
        self.keep_only(&[]);
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fetch(id: &str, repos: &[String], dir: &Path) -> Option<CharacterEntry> {
    // The user may have removed a character that ships with the app: no download needed.
    if extract_bundled_character(id, dir) {
        let dir = dir.join(id);
        return Some(CharacterEntry {
            id: id.to_string(),
            name: load_manifest(&dir, id).name,
            dir,
        });
    }
    fetch_from_store(id, repos, dir)
}

fn fetch_from_store(id: &str, repos: &[String], dir: &Path) -> Option<CharacterEntry> {
    let sources = std::iter::once(OFFICIAL_CATALOG_URL).chain(repos.iter().map(String::as_str));
    for source in sources {
        let Ok(catalog) = load_catalog(source) else {
            continue;
        };
        let Some(extension) = catalog
            .extensions
            .iter()
            .find(|e| e.kind == "character" && e.id.eq_ignore_ascii_case(id))
        else {
            continue;
        };
        if fs::create_dir_all(dir).is_err() {
            return None;
        }
        if let Ok(meta) = install_extension(extension, dir) {
            return Some(CharacterEntry {
                dir: dir.join(&meta.id),
                id: meta.id,
                name: meta.name,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_store(id: &str, _: &[String], dir: &Path) -> Option<CharacterEntry> {
        if id != "kiku" {
            return None;
        }
        fs::create_dir_all(dir.join(id)).unwrap();
        Some(CharacterEntry {
            id: id.into(),
            name: "Kiku".into(),
            dir: dir.join(id),
        })
    }

    fn wait(guests: &mut GuestCharacters, id: &str) -> Option<PathBuf> {
        for _ in 0..200 {
            if let Some(entry) = guests.get(id, &[]) {
                return Some(entry.dir.clone());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn a_borrowed_character_lasts_only_while_a_friend_uses_it() {
        let root = std::env::temp_dir().join(format!("chibi_guests_{}", std::process::id()));
        fs::create_dir_all(root.join("left-by-a-crash")).unwrap();
        let mut guests = GuestCharacters::with_fetch(root.clone(), fake_store);
        assert!(!root.exists());

        let dir = wait(&mut guests, "Kiku").expect("downloaded");
        assert!(dir.is_dir());
        guests.keep_only(&["KIKU".to_string()]);
        assert!(dir.is_dir());
        guests.keep_only(&[]);
        assert!(!dir.exists() && guests.ids().next().is_none());

        assert!(guests.get("../../etc", &[]).is_none() && guests.ids().next().is_none());
        assert!(wait(&mut guests, "kiku").is_some());
        drop(guests);
        assert!(!root.exists());
    }

    #[test]
    fn bundled_characters_need_no_download() {
        let root = std::env::temp_dir().join(format!("chibi_bundled_{}", std::process::id()));
        let mut guests = GuestCharacters::new(root);
        let dir = wait(&mut guests, "mochi-cat").expect("ships with the app");
        assert!(dir.join("sprites/idle.png").is_file() || dir.join("idle.png").is_file());
    }

    #[test]
    #[ignore = "downloads a real pack from the official catalog"]
    fn live_download_from_the_store() {
        let root = std::env::temp_dir().join(format!("chibi_guests_live_{}", std::process::id()));
        let entry = fetch_from_store("endercito", &[], &root).expect("in the store");
        assert!(entry.dir.join("character.toml").is_file());
        let _ = fs::remove_dir_all(root);
    }
}
