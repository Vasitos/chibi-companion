// Descargas: se consulta la última release al cargar. Sin red, los enlaces del HTML ya llevan a GitHub.
const REPO = 'https://github.com/Vasitos/chibi-companion/';
const API = 'https://api.github.com/repos/Vasitos/chibi-companion/releases/latest';
const CACHE_KEY = 'chibi-release';
const CACHE_MS = 10 * 60 * 1000;

/** Archivos de cada plataforma, del preferido al alternativo. */
export const PLATFORMS = {
  windows: [/windows-x86_64\.exe$/, /windows-x86_64\.zip$/],
  macos: [/macos-universal\.zip$/],
  ubuntu: [/ubuntu_amd64\.deb$/, /linux-ubuntu-x86_64\.tar\.gz$/],
  fedora: [/\.rpm$/, /linux-fedora-x86_64\.tar\.gz$/],
  arch: [/\.pkg\.tar\.zst$/, /linux-arch-x86_64\.tar\.gz$/],
};

export const assetsFor = (platform, assets) =>
  PLATFORMS[platform].flatMap((re) => assets.find((a) => re.test(a.name)) ?? []);

/** Devuelve una clave de PLATFORMS, o null en móviles y sistemas sin versión. */
export function detectPlatform(nav) {
  const ua = nav.userAgent || '';
  const os = nav.userAgentData?.platform || ua;
  if (nav.userAgentData?.mobile || /Android|iPhone|iPad|CrOS|Chrome OS/i.test(os + ua)) return null;
  if (/Win/i.test(os)) return 'windows';
  // iPadOS se presenta como Mac, pero con pantalla táctil.
  if (/Mac/i.test(os)) return nav.maxTouchPoints > 1 ? null : 'macos';
  if (/Linux|X11/i.test(os)) {
    if (/Fedora/i.test(ua)) return 'fedora';
    if (/Arch/i.test(ua)) return 'arch';
    return 'ubuntu';
  }
  return null;
}

export function readRelease(json) {
  const assets = (json.assets ?? [])
    .filter((a) => String(a.browser_download_url).startsWith(`${REPO}releases/download/`))
    .map((a) => ({ name: a.name, size: a.size, url: a.browser_download_url }));
  if (!/^v?\d+\.\d+/.test(json.tag_name) || !assets.length) throw new Error('Respuesta de GitHub no utilizable');
  return { tag: json.tag_name, assets };
}

export async function latestRelease() {
  try {
    const cached = JSON.parse(sessionStorage.getItem(CACHE_KEY));
    if (cached && Date.now() - cached.at < CACHE_MS) return cached.release;
  } catch { /* caché ilegible o bloqueada: se consulta de nuevo */ }
  const res = await fetch(API, {
    headers: { Accept: 'application/vnd.github+json' },
    signal: AbortSignal.timeout(8000),
  });
  if (!res.ok) throw new Error(`GitHub respondió ${res.status}`);
  const release = readRelease(await res.json());
  try {
    sessionStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), release }));
  } catch { /* sin almacenamiento: solo se pierde la caché */ }
  return release;
}
