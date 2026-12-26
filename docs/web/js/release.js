// Descargas: releases.json se genera en cada despliegue (pages.yml) con toManifest().
// Si aún es la plantilla vacía o no carga, se consulta la API pública.
const REPO = 'https://github.com/Vasitos/chibi-companion/';
const API = 'https://api.github.com/repos/Vasitos/chibi-companion/releases/latest';

const ASSETS = {
  windows_installer: /^ChibiCompanion-Setup-.*windows-x86_64\.exe$/,
  windows_portable: /^ChibiCompanion-Portable-.*windows-x86_64\.exe$/,
  windows_portable_zip: /^ChibiCompanion-(?!Setup-|Portable-).*windows-x86_64\.zip$/,
  windows_exe: /^ChibiCompanion-(?!Setup-|Portable-).*windows-x86_64\.exe$/,
  macos_dmg: /\.dmg$/,
  macos_zip: /macos-universal\.zip$/,
  linux_deb: /\.deb$/,
  linux_rpm: /\.rpm$/,
  linux_arch: /\.pkg\.tar\.zst$/,
  sha256sums: /^SHA256SUMS\.txt$/,
};

/** Archivos de cada plataforma, del preferido al alternativo. */
export const PLATFORMS = {
  windows: ['windows_installer', 'windows_exe', 'windows_portable', 'windows_portable_zip'],
  windows_portable: ['windows_portable', 'windows_portable_zip'],
  macos: ['macos_dmg', 'macos_zip'],
  ubuntu: ['linux_deb'],
  fedora: ['linux_rpm'],
  arch: ['linux_arch'],
};

/** Enlace directo para la plataforma, o undefined si la versión no lo trae. */
export const downloadFor = (platform, assets) => PLATFORMS[platform].map((key) => assets[key]).find(Boolean);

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

/** Convierte una release de la API de GitHub al formato de releases.json. */
export const toManifest = (release) => ({
  version: release.tag_name,
  published_at: release.published_at,
  notes: release.body ?? '',
  assets: Object.fromEntries(Object.entries(ASSETS).map(([key, re]) =>
    [key, release.assets?.find((a) => re.test(a.name))?.browser_download_url ?? null])),
});

/** Descarta enlaces ajenos al proyecto y falla si no queda nada que descargar. */
export function readManifest(json) {
  const assets = Object.fromEntries(Object.keys(ASSETS).map((key) => {
    const url = json.assets?.[key];
    return [key, String(url).startsWith(`${REPO}releases/download/`) ? url : null];
  }));
  if (!/^v?\d+\.\d+/.test(json.version) || !Object.keys(PLATFORMS).some((p) => downloadFor(p, assets))) {
    throw new Error('No hay descargas publicadas');
  }
  return { ...json, assets };
}

async function getJson(url) {
  const res = await fetch(url, { cache: 'no-cache', signal: AbortSignal.timeout(6000) });
  if (!res.ok) throw new Error(`${url} respondió ${res.status}`);
  return res.json();
}

export async function latestRelease() {
  try {
    return readManifest(await getJson('./releases.json'));
  } catch {
    return readManifest(toManifest(await getJson(API)));
  }
}
