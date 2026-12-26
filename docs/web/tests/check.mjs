// Comprobación del sitio, sin dependencias: node docs/web/tests/check.mjs
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { CHARACTERS } from '../js/characters.js';
import { STATES } from '../js/states.js';
import { buildToml, slug } from '../js/toml.js';
import { assetsFor, detectPlatform, PLATFORMS, readRelease } from '../js/release.js';

const root = new URL('../', import.meta.url);
const read = (p) => readFileSync(new URL(p, root), 'utf8');
const exists = (p, from = root) => existsSync(new URL(p, from));

// Rutas: todo lo que enlazan el HTML y el CSS existe, y cada #ancla tiene destino.
const html = read('index.html');
for (const [, p] of html.matchAll(/(?:src|href|srcset)="(\.\/[^"]+)"/g)) assert(exists(p), `falta ${p}`);
const css = read('css/site.css');
for (const [, p] of css.matchAll(/url\(([^)]+)\)/g)) assert(exists(p, new URL('css/', root)), `falta ${p}`);
const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
assert.equal(new Set(ids).size, ids.length, 'hay ids repetidos');
for (const [, id] of html.matchAll(/href="#([^"]+)"/g)) assert(ids.includes(id), `ancla sin destino: #${id}`);
for (const [, id] of read('js/app.js').matchAll(/\$\('#([\w-]+)'\)/g)) assert(ids.includes(id), `app.js busca #${id}`);

// Sprites: cada pose resuelta y cada cuadro de animación tienen su archivo.
assert.equal(STATES.length, 28);
for (const [id, c] of Object.entries(CHARACTERS)) {
  const files = [...Object.values(c.sprites), ...Object.values(c.animations).flatMap((a) => a.frames)];
  for (const f of files) assert(exists(`assets/characters/${id}/${f}.webp`), `falta ${id}/${f}`);
  for (const s of STATES) assert(c.sprites[s.key], `${id} no resuelve ${s.key}`);
}

// character.toml: escapa comillas, omite frases vacías y deja las claves raíz antes de las tablas.
const toml = buildToml({
  name: 'Lu "Luz"', author: '', description: 'a\\b', size: 195, musicSilent: true, dance: true,
  poses: ['idle'], phrases: { intro: ' Hola \n\n¡Ey!', pet: '  ' },
});
assert.match(toml, /^name = "Lu \\"Luz\\""\nauthor = "Tu Nombre"/);
assert.match(toml, /description = "a\\\\b"/);
assert.match(toml, /\[phrases\]\nintro = \["Hola", "¡Ey!"\]\n$/);
assert(toml.indexOf('default_size') < toml.indexOf('[sprites]'));
assert.equal(slug('  Ñandú Azul!! '), 'nandu-azul');
assert.equal(slug('猫'), 'mi-chibi');

// Releases: nombres reales de v3.8.1, que no trae .exe, y enlaces ajenos descartados.
const base = 'https://github.com/Vasitos/chibi-companion/releases/download/v3.8.1/';
const names = [
  'chibi-companion-3.8.1-1-arch-x86_64.pkg.tar.zst', 'chibi-companion-3.8.1-1.fedora.x86_64.rpm', 'chibi-companion_3.8.1_ubuntu_amd64.deb',
  'ChibiCompanion-v3.8.1-linux-arch-x86_64.tar.gz', 'ChibiCompanion-v3.8.1-linux-fedora-x86_64.tar.gz', 'ChibiCompanion-v3.8.1-linux-ubuntu-x86_64.tar.gz',
  'ChibiCompanion-v3.8.1-macos-universal.zip', 'ChibiCompanion-v3.8.1-windows-x86_64.zip', 'SHA256SUMS.txt',
];
const json = { tag_name: 'v3.8.1', assets: names.map((name) => ({ name, size: 1, browser_download_url: base + name })) };
json.assets.push({ name: 'x-windows-x86_64.exe', size: 1, browser_download_url: 'https://example.com/x.exe' });
const { assets } = readRelease(json);
const first = (p) => assetsFor(p, assets)[0].name;
assert.equal(first('windows'), names[7]);
assert.equal(first('macos'), names[6]);
assert.equal(first('ubuntu'), names[2]);
assert.equal(first('fedora'), names[1]);
assert.equal(first('arch'), names[0]);
for (const p of Object.keys(PLATFORMS)) if (p !== 'windows' && p !== 'macos') assert.equal(assetsFor(p, assets).length, 2);
assert.throws(() => readRelease({ message: 'rate limit' }));

const ua = (userAgent, extra = {}) => detectPlatform({ userAgent, maxTouchPoints: 0, ...extra });
assert.equal(ua('Mozilla/5.0 (Windows NT 10.0; Win64; x64)'), 'windows');
assert.equal(ua('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'), 'macos');
assert.equal(ua('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', { maxTouchPoints: 5 }), null);
assert.equal(ua('Mozilla/5.0 (X11; Fedora; Linux x86_64)'), 'fedora');
assert.equal(ua('Mozilla/5.0 (X11; Linux x86_64)', { userAgentData: { platform: 'Linux', mobile: false } }), 'ubuntu');
assert.equal(ua('Mozilla/5.0 (Linux; Android 15)'), null);

console.log(`Sitio correcto: ${ids.length} ids, ${Object.keys(CHARACTERS).length} personajes.`);
