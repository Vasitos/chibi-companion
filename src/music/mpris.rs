//! Read active media sessions from the user's D-Bus session without a subprocess.
use super::{ActivityKind, MediaSessionSnapshot};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::blocking::{connection::Builder, fdo::DBusProxy, Connection};
use zbus::zvariant::OwnedValue;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
const MAX_PLAYERS: usize = 16;

#[derive(Default)]
pub(super) struct Monitor {
    connection: Option<Connection>,
    retry_after: Option<Instant>,
}

impl Monitor {
    pub(super) fn poll(&mut self) -> (Vec<MediaSessionSnapshot>, u32) {
        let now = Instant::now();
        if self.retry_after.is_some_and(|until| now < until) {
            return (Vec::new(), 0);
        }
        if self.connection.is_none() {
            self.connection = Builder::session()
                .and_then(|builder| builder.method_timeout(Duration::from_millis(350)).build())
                .ok();
        }
        if let Some(result) = self.connection.as_ref().and_then(|bus| snapshot(bus).ok()) {
            return result;
        }
        self.connection = None;
        self.retry_after = Some(now + Duration::from_secs(15));
        (Vec::new(), 0)
    }
}

fn snapshot(bus: &Connection) -> zbus::Result<(Vec<MediaSessionSnapshot>, u32)> {
    let names = DBusProxy::new(bus)?.list_names()?;
    let mut names: Vec<_> = names.iter().filter_map(|name| {
        name.as_str().strip_prefix(PREFIX).map(|source| (source, name.as_str()))
    }).collect();
    names.sort_unstable();
    let total = names.len() as u32;
    let sessions = names.into_iter().take(MAX_PLAYERS)
        .filter_map(|(source, destination)| player(bus, source, destination))
        .collect();
    Ok((sessions, total))
}

fn player(bus: &Connection, source: &str, destination: &str) -> Option<MediaSessionSnapshot> {
    let response = bus.call_method(
        Some(destination), PATH, Some("org.freedesktop.DBus.Properties"),
        "GetAll", &(INTERFACE,),
    ).ok()?;
    let mut properties: HashMap<String, OwnedValue> = response.body().deserialize().ok()?;
    if string(&properties, "PlaybackStatus") != "Playing" {
        return None;
    }
    let metadata: HashMap<String, OwnedValue> =
        properties.remove("Metadata")?.try_into().ok()?;
    let artist = metadata.get("xesam:artist").and_then(|value| {
        let value = value.try_clone().ok()?;
        Vec::<String>::try_from(value).ok()
    }).unwrap_or_default().join(", ");
    Some(MediaSessionSnapshot {
        source: source.to_owned(),
        title: string(&metadata, "xesam:title").to_string(),
        artist,
        album: string(&metadata, "xesam:album").to_string(),
        media_kind: resource_kind(string(&metadata, "xesam:url")),
    })
}

fn string<'a>(map: &'a HashMap<String, OwnedValue>, name: &str) -> &'a str {
    map.get(name).and_then(|value| <&str>::try_from(value).ok()).unwrap_or_default()
}

/// URLs are consulted only to distinguish audio from video and never retained.
fn resource_kind(url: &str) -> ActivityKind {
    if let Some((scheme, rest)) = url.split_once("://") {
        if matches!(scheme, "http" | "https") {
            let host = rest.split(['/', ':', '?', '#']).next().unwrap_or_default();
            if ["open.spotify.com", "music.youtube.com", "music.apple.com", "soundcloud.com",
                "www.deezer.com", "listen.tidal.com", "tidal.com"]
                .iter().any(|known| host.eq_ignore_ascii_case(known))
            {
                return ActivityKind::Music;
            }
        } else if scheme == "file" {
            let path = rest.split(['?', '#']).next().unwrap_or_default();
            let extension = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase());
            return match extension.as_deref() {
                Some("mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" | "aiff" | "alac") => ActivityKind::Music,
                Some("mp4" | "webm" | "mkv" | "avi" | "mov" | "wmv" | "m4v" | "mpeg") => ActivityKind::Watching,
                _ => ActivityKind::None,
            };
        }
    }
    ActivityKind::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_mixed_media_sources_without_sending_the_resource_url() {
        assert_eq!(resource_kind("file:///music/Track.FLAC"), ActivityKind::Music);
        assert_eq!(resource_kind("file:///videos/movie.mkv"), ActivityKind::Watching);
        assert_eq!(resource_kind("https://music.youtube.com/watch?v=test"), ActivityKind::Music);
        assert_eq!(resource_kind("https://www.youtube.com/watch?v=test"), ActivityKind::None);
        assert_eq!(resource_kind("https://unrelated.test/open.spotify.com"), ActivityKind::None);
    }
}
