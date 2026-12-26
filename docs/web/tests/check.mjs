// Comprobación del sitio, sin dependencias: node docs/web/tests/check.mjs
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { CHARACTERS } from '../js/characters.js';
import { STATES } from '../js/states.js';
import { buildToml, slug } from '../js/toml.js';
import { detectPlatform, downloadFor, readManifest, toManifest } from '../js/release.js';
import { LANGS, STRINGS, STATE_EVENTS, CHARACTER_PHRASES, detectLang } from '../js/i18n.js';

const root = new URL('../', import.meta.url);
const read = (p) => readFileSync(new URL(p, root), 'utf8');
const exists = (p, from = root) => existsSync(new URL(p, from));

// Rutas: todo lo que enlazan los HTML y el CSS existe, y cada #ancla tiene destino.
const html = read('index.html');
const docsHtml = read('docs.html');
for (const doc of [html, docsHtml]) {
  for (const [, p] of doc.matchAll(/(?:src|href|srcset)="(\.\/[^"#]+)(?:#[^"]*)?"/g)) assert(exists(p), `falta ${p}`);
  const docIds = [...doc.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
  assert.equal(new Set(docIds).size, docIds.length, 'hay ids repetidos');
  for (const [, id] of doc.matchAll(/href="#([^"]+)"/g)) assert(docIds.includes(id), `ancla sin destino: #${id}`);
  for (const [, key] of doc.matchAll(/data-i18n(?:-html|-ph|-aria)?="([^"]+)"/g)) assert(key in STRINGS.es, `falta STRINGS.es.${key}`);
}
const css = read('css/site.css');
for (const [, p] of css.matchAll(/url\(([^)]+)\)/g)) assert(exists(p, new URL('css/', root)), `falta ${p}`);
const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
const docsIds = [...docsHtml.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
for (const [, id] of read('js/app.js').matchAll(/\$\('#([\w-]+)'\)/g)) assert(ids.includes(id), `app.js busca #${id}`);
for (const [, id] of read('js/docs.js').matchAll(/\$\('#([\w-]+)'\)/g)) assert(docsIds.includes(id), `docs.js busca #${id}`);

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

// Releases: siempre el instalador nativo; .zip solo en macOS sin .dmg, y nunca .tar.gz ni enlaces ajenos.
const base = 'https://github.com/Vasitos/chibi-companion/releases/download/v9.1.0/';
const release = (...names) => ({ tag_name: 'v9.1.0', assets: names.map((name) => ({ name, browser_download_url: base + name })) });
const old = [
  'chibi-companion-9.1.0-1-arch-x86_64.pkg.tar.zst', 'chibi-companion-9.1.0-1.fedora.x86_64.rpm', 'chibi-companion_9.1.0_ubuntu_amd64.deb',
  'ChibiCompanion-v9.1.0-linux-arch-x86_64.tar.gz', 'ChibiCompanion-v9.1.0-linux-ubuntu-x86_64.tar.gz',
  'ChibiCompanion-v9.1.0-macos-universal.zip', 'ChibiCompanion-v9.1.0-windows-x86_64.zip', 'SHA256SUMS.txt',
];
const exe = 'ChibiCompanion-v9.1.0-windows-x86_64.exe';
const portable = 'ChibiCompanion-Portable-v9.1.0-windows-x86_64.exe';
const setup = 'ChibiCompanion-Setup-v9.1.0-windows-x86_64.exe';
const dmg = 'ChibiCompanion-v9.1.0-macos-universal.dmg';
const pick = (platform, ...names) => downloadFor(platform, readManifest(toManifest(release(...names))).assets)?.replace(base, '');
assert.equal(pick('windows', ...old), old[6]);
assert.equal(pick('windows', ...old, exe), exe);
assert.equal(pick('windows', ...old, exe, setup), setup);
assert.equal(pick('windows_portable', ...old), old[6]);
assert.equal(pick('windows_portable', ...old, portable, setup), portable);
assert.equal(pick('macos', ...old), old[5]);
assert.equal(pick('macos', ...old, dmg), dmg);
assert.equal(pick('ubuntu', ...old), old[2]);
assert.equal(pick('fedora', ...old), old[1]);
assert.equal(pick('arch', ...old), old[0]);
assert.throws(() => readManifest(toManifest({ message: 'rate limit' })));
assert.throws(() => readManifest({ version: 'v9.1.0', assets: { windows_exe: 'https://example.com/x.exe' } }));
// La plantilla del repo tiene las mismas claves que genera pages.yml y está vacía: activa la consulta a la API.
const template = JSON.parse(read('releases.json'));
assert.deepEqual(Object.keys(template.assets), Object.keys(toManifest({}).assets));
assert.throws(() => readManifest(template));

const ua = (userAgent, extra = {}) => detectPlatform({ userAgent, maxTouchPoints: 0, ...extra });
assert.equal(ua('Mozilla/5.0 (Windows NT 10.0; Win64; x64)'), 'windows');
assert.equal(ua('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'), 'macos');
assert.equal(ua('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', { maxTouchPoints: 5 }), null);
assert.equal(ua('Mozilla/5.0 (X11; Fedora; Linux x86_64)'), 'fedora');
assert.equal(ua('Mozilla/5.0 (X11; Linux x86_64)', { userAgentData: { platform: 'Linux', mobile: false } }), 'ubuntu');
assert.equal(ua('Mozilla/5.0 (Linux; Android 15)'), null);

// Idiomas: detección automática por idioma/región y paridad de claves entre es, en y ja.
assert.equal(detectLang({ languages: ['es-CO', 'en-US'] }), 'es');
assert.equal(detectLang({ languages: ['en-GB', 'es'] }), 'en');
assert.equal(detectLang({ languages: ['ja-JP', 'en'] }), 'ja');
assert.equal(detectLang({ languages: ['fr-FR', 'de-DE'] }), 'en');
assert.equal(detectLang({ language: 'ja' }), 'ja');
const baseKeys = Object.keys(STRINGS.es).sort();
for (const code of LANGS) {
  assert.deepEqual(Object.keys(STRINGS[code]).sort(), baseKeys, `faltan claves en STRINGS.${code}`);
  for (const s of STATES) assert(STATE_EVENTS[code][s.key], `falta STATE_EVENTS.${code}.${s.key}`);
}
// Todo texto marcado en el HTML existe, y las listas y mapas de Chibi Link y del ritmo están completos en cada idioma.
for (const [, key] of html.matchAll(/data-i18n(?:-html|-ph|-aria)?="([^"]+)"/g)) assert(key in STRINGS.es, `falta STRINGS.es.${key}`);
const peerActs = [...html.matchAll(/data-peer-act="([^"]+)"/g)].map((m) => m[1]);
assert(peerActs.length > 0);
for (const code of LANGS) {
  assert.deepEqual(Object.keys(STRINGS[code].linkActs), peerActs, `linkActs.${code}`);
  assert.equal(STRINGS[code].paceNames.length, Number(html.match(/id="pace"[^>]*max="(\d+)"/)[1]) + 1, `paceNames.${code}`);
  assert.equal(STRINGS[code].linkSamples.length, STRINGS.es.linkSamples.length, `linkSamples.${code}`);
}
for (const code of ['en', 'ja']) {
  for (const [id, c] of Object.entries(CHARACTERS)) {
    for (const key of Object.keys(c.phrases)) {
      assert(CHARACTER_PHRASES[code]?.[id]?.[key]?.length, `falta CHARACTER_PHRASES.${code}.${id}.${key}`);
    }
  }
}

console.log(`Sitio correcto: ${ids.length} ids, ${Object.keys(CHARACTERS).length} personajes, ${LANGS.length} idiomas.`);
