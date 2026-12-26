import { CHARACTERS } from './characters.js';
import { STATES } from './states.js';
import { Chibi, PRESETS } from './chibi.js';
import { buildToml, slug } from './toml.js';
import { detectPlatform, downloadFor, latestRelease, PLATFORMS } from './release.js';
import { LANGS, STRINGS, STATE_EVENTS, detectLang } from './i18n.js';

const $ = (s, root = document) => root.querySelector(s);
const $$ = (s, root = document) => [...root.querySelectorAll(s)];
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};
const icon = (name) => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', 'icon');
  svg.setAttribute('aria-hidden', 'true');
  svg.innerHTML = `<use href="#i-${name}"/>`;
  return svg;
};
const store = {
  get(key) { try { return localStorage.getItem(key); } catch { return null; } },
  set(key, value) { try { localStorage.setItem(key, value); } catch { /* modo privado: no se recuerda */ } },
};
let lang = LANGS.includes(store.get('chibi-lang')) ? store.get('chibi-lang') : detectLang(navigator);
const t = () => STRINGS[lang];
const onLangChange = [];
const ES_DOCS_PANELS = Object.fromEntries($$('[role=tabpanel]').map((p) => [p.id, p.innerHTML]));
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const comma = (n, digits) => n.toLocaleString(lang, { minimumFractionDigits: digits, maximumFractionDigits: digits });
const sprite = (id, file) => `./assets/characters/${id}/${file}.webp`;
/** Marca con aria-pressed el botón elegido de un grupo. */
const press = (buttons, active) => buttons.forEach((b) => b.setAttribute('aria-pressed', b === active));

const chibi = new Chibi($('#layer'));
if (new URLSearchParams(location.search).has('debug')) window.chibi = chibi;

/* ================= Secciones y coreografía ================= */

const sections = $$('[data-section]');
let section = null;
let activity = 'gaming';
// Pose y frase (de su character.toml) con que la chibi recibe cada sección.
const SCENES = {
  inicio: { pose: 'idle', gesture: 'wave', phrase: 'intro' },
  actividad: { pose: () => activity },
  link: { pose: 'idle' },
  fisica: { pose: 'idle', gesture: 'wave', phrase: 'wave' },
  estudio: { pose: 'study' },
  rendimiento: { pose: 'sitting_idle', phrase: 'tea' },
  crear: { pose: 'curious', gesture: 'wink', phrase: 'wink' },
  docs: { pose: 'study' },
  descargar: { pose: 'happy', gesture: 'dance', phrase: 'dance' },
};

function spot(target) {
  const wide = innerWidth > 820;
  const anchor = $('[data-anchor]', target);
  if (anchor) {
    const r = anchor.getBoundingClientRect();
    const hero = target.id === 'inicio';
    if (wide) return { x: r.left + r.width / 2, size: Math.min(chibi.floor * (hero ? 0.68 : 0.4), hero ? 620 : 330, r.width) };
    // En el teléfono solo ocupa el centro si hay un hueco libre a la vista.
    const free = chibi.floor - (hero ? anchor.offsetTop : r.top);
    if (free >= 130) return hero ? { x: innerWidth - Math.min(free, 230) * 0.36, size: Math.min(free, 230) } : { x: innerWidth / 2, size: Math.min(free, 260) };
  }
  if (!wide) return { x: innerWidth - 50, size: 122 };
  const wrap = $('.wrap', target);
  const right = wrap.getBoundingClientRect().right - parseFloat(getComputedStyle(wrap).paddingRight);
  const rail = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--rail'));
  // El carril empieza donde acaba el contenido.
  return { x: Math.min(right + (rail + 36) / 2 + 8, innerWidth - rail / 2), size: rail > 200 ? 215 : 170 };
}

function enter(next, first) {
  section = next;
  const scene = SCENES[next.id];
  for (const a of $$('#apps a, .start-links a')) {
    a.toggleAttribute('aria-current', a.hash === `#${next.id}`);
    if (a.hasAttribute('aria-current')) a.setAttribute('aria-current', 'true');
  }
  $('#layer').classList.toggle('hero-bubble', next.id === 'inicio' && innerWidth > 820);
  // En Chibi Link ya está dentro del escritorio de la demostración, junto a la de Lenis.
  $('#layer').classList.toggle('is-away', next.id === 'link');
  chibi.releasePlacement();
  chibi.hush();
  chibi.setBase(typeof scene.pose === 'function' ? scene.pose() : scene.pose);
  const { x, size } = spot(next);
  if (first) chibi.teleport(x, size);
  else chibi.goTo(x, size);
  renderHud();
  clearTimeout(enter.timer);
  // Espera a que termine de caminar antes de saludar.
  enter.timer = setTimeout(() => {
    const phrase = roomToTalk() ? scene.phrase : null;
    if (scene.gesture) chibi.gesture(scene.gesture, 2.6, phrase, { talk: next.id === 'inicio' ? 6.5 : 3.6, ambient: true });
    else if (phrase) chibi.sayPhrase(phrase, 3.6, true);
  }, first ? 500 : 1300);
}

// En pantallas pequeñas la burbuja taparía el texto: solo habla sola si la portada le deja hueco.
const roomToTalk = () => innerWidth > 820 || (section.id === 'inicio' && chibi.floor - $('.hero-stage').offsetTop >= 130);

// En la portada sigue hablando de vez en cuando.
setInterval(() => {
  if (section?.id === 'inicio' && !document.hidden && !chibi.talking && roomToTalk()) chibi.sayPhrase(Math.random() < 0.5 ? 'intro' : 'wave', 6, true);
}, 9000);

let onStage = false;
let scrollQueued = false;
function onScroll() {
  scrollQueued = false;
  const middle = innerHeight * 0.55;
  const next = sections.findLast((s) => s.getBoundingClientRect().top <= middle) ?? sections[0];
  if (next !== section) enter(next, !section);
  if (next.id === 'fisica' && innerWidth <= 820) {
    const inStage = $('.play-stage').getBoundingClientRect().top < chibi.floor - 220;
    if (inStage !== onStage) { onStage = inStage; const { x, size } = spot(next); chibi.goTo(x, size); }
  }
  if (next.id === 'actividad' && isPinned()) {
    const r = next.getBoundingClientRect();
    const progress = -r.top / (r.height - innerHeight);
    const i = Math.min(ACTS.length - 1, Math.max(0, Math.floor(progress * ACTS.length)));
    setActivity(ACTS[i]);
  }
}
addEventListener('scroll', () => {
  if (!scrollQueued) { scrollQueued = true; requestAnimationFrame(onScroll); }
}, { passive: true });
addEventListener('resize', () => {
  chibi.measure();
  fitName();
  if (!section) return;
  $('#layer').classList.toggle('hero-bubble', section.id === 'inicio' && innerWidth > 820);
  const { x, size } = spot(section);
  chibi.teleport(x, size);
});

/* ================= Personajes ================= */

function pickInitialCharacter() {
  const ids = Object.keys(CHARACTERS);
  let last = null;
  try { last = sessionStorage.getItem('chibi-last-char'); } catch {}
  const pool = ids.length > 1 && last ? ids.filter((id) => id !== last) : ids;
  const chosen = pool[Math.floor(Math.random() * pool.length)];
  try { sessionStorage.setItem('chibi-last-char', chosen); } catch {}
  return chosen;
}

chibi.id = pickInitialCharacter();

const cast = el('div', { className: 'cast-list' });
$('#cast').append(cast);
for (const [id, c] of Object.entries(CHARACTERS)) {
  cast.append(el('label', { title: c.name },
    el('input', { type: 'radio', name: 'character', value: id, checked: id === chibi.id }),
    el('img', { src: sprite(id, 'idle'), alt: '', width: 42, height: 42 }), c.name));
}
cast.addEventListener('change', (e) => setCharacter(e.target.value));

const BACKDROP = { 'drx-akali-elite': 'AKALI', rias: 'RIAS', reizon: 'REIZON', 'mochi-cat': 'MOCHI', 'sunny-star': 'SUNNY' };
function paintName(id) {
  const letters = [...BACKDROP[id]].map((ch, i) => {
    const s = el('span', { textContent: ch });
    s.style.setProperty('--i', i);
    return s;
  });
  $('#hero-name').replaceChildren(...letters);
  fitName();
}
/** El nombre llena el ancho de la portada, sin pasar de poco más de media pantalla de alto. */
function fitName() {
  const name = $('#hero-name');
  name.style.setProperty('--fit', '100px');
  const size = Math.min((100 * $('#inicio').clientWidth) / name.offsetWidth, innerHeight * 0.62);
  name.style.setProperty('--fit', `${size}px`);
}

function updateLandNote(id) {
  $('#land-note').textContent = CHARACTERS[id].phrases.hard_land
    ? t().landHard
    : t().landSoft(CHARACTERS[id].name);
}

async function setCharacter(id) {
  paintName(id);
  await chibi.setCharacter(id);
  syncDesk();
  $('#dock img').src = sprite(id, 'idle');
  updateLandNote(id);
  renderStates();
  chibi.gesture('wave', 2.8, 'intro', { talk: 6 });
}

/* ================= Actividad ================= */

const actButtons = $$('#acts button');
const ACTS = actButtons.map((b) => b.dataset.act);
const scene = $('#actividad');
scene.classList.add('is-long');
const isPinned = () => getComputedStyle($('.scene-pin')).position === 'sticky';

function setActivity(act) {
  if (act === activity) return;
  activity = act;
  press(actButtons, actButtons.find((b) => b.dataset.act === act));
  for (const n of $$('[data-act-note]')) n.hidden = n.dataset.actNote !== act;
  for (const s of $$('[data-screen]')) s.hidden = s.dataset.screen !== act;
  if (section?.id === 'actividad') chibi.setBase(act);
}
for (const [i, b] of actButtons.entries()) {
  b.addEventListener('click', () => {
    if (isPinned()) {
      const top = scene.offsetTop + ((i + 0.5) / ACTS.length) * (scene.offsetHeight - innerHeight);
      scrollTo({ top, behavior: 'instant' });
    }
    setActivity(ACTS[i]);
  });
}
$('#eq').append(...Array.from({ length: 22 }, (_, i) => {
  const bar = el('i');
  bar.style.setProperty('--d', (i * 7) % 11);
  bar.style.setProperty('--h', ((i * 5) % 9) / 9);
  return bar;
}));

// La "partida": una serpiente que juega sola mientras la escena está a la vista.
{
  const canvas = $('#snake');
  const ctx = canvas.getContext('2d');
  const COLS = 20, ROWS = 12, W = canvas.width / COLS, H = canvas.height / ROWS;
  let body, food;
  const has = (x, y) => body.some((p) => p[0] === x && p[1] === y);
  const newFood = () => {
    do food = [Math.floor(Math.random() * COLS), Math.floor(Math.random() * ROWS)]; while (has(...food));
  };
  const start = () => { body = Array.from({ length: 7 }, (_, i) => [9 - i, 6]); newFood(); };
  const step = () => {
    const [x, y] = body[0];
    const free = [[1, 0], [-1, 0], [0, 1], [0, -1]]
      .map(([dx, dy]) => [x + dx, y + dy])
      .filter(([nx, ny]) => nx >= 0 && ny >= 0 && nx < COLS && ny < ROWS && !has(nx, ny));
    if (!free.length) return start();
    const dist = ([a, b]) => Math.abs(a - food[0]) + Math.abs(b - food[1]);
    const head = free.sort((a, b) => dist(a) - dist(b))[0];
    body.unshift(head);
    if (dist(head) === 0 && body.length < 40) newFood();
    else {
      if (dist(head) === 0) newFood();
      body.pop();
    }
  };
  const draw = () => {
    const css = getComputedStyle(canvas);
    const color = (name) => css.getPropertyValue(name);
    ctx.fillStyle = color('--bg');
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = color('--surface');
    for (let i = 0; i < COLS * ROWS; i++) {
      if ((i + Math.floor(i / COLS)) % 2) ctx.fillRect((i % COLS) * W, Math.floor(i / COLS) * H, W, H);
    }
    const cell = ([x, y], pad) => { ctx.beginPath(); ctx.roundRect(x * W + pad, y * H + pad, W - pad * 2, H - pad * 2, 7); ctx.fill(); };
    ctx.fillStyle = color('--text');
    body.forEach((p, i) => cell(p, i ? 3 : 1));
    ctx.fillStyle = color('--accent');
    cell(food, 6);
  };
  start();
  draw();
  setInterval(() => {
    if (document.hidden || section?.id !== 'actividad' || activity !== 'gaming') return;
    if (!reduced.matches) step();
    draw();
  }, 130);
}

/* ================= Chibi Link ================= */

const PEER = 'Lenis';
const deskMe = new Chibi($('#desk-me'), { sideBubble: false });
const deskPeer = new Chibi($('#desk-peer'), { sideBubble: false });
let deskReady = false;
/** Pone en el escritorio de la demo a tu personaje y, al lado, a uno distinto. */
function syncDesk() {
  if (!deskReady) return;
  deskMe.setCharacter(chibi.id);
  deskPeer.setCharacter(chibi.id === 'rias' ? 'drx-akali-elite' : 'rias');
}
{
  const desk = $('#desk');
  const input = $('#link-msg');
  const buttons = $$('#link-acts button');
  let act = 'gaming', online = true, onScreen = false, sample = 0, timer;

  const paint = () => {
    const s = t();
    $('#link-pill').textContent = `${PEER} · ${s.linkActs[act]}`;
    $('#link-status').textContent = online ? s.linkOnline(PEER) : s.linkSearching(PEER);
    input.placeholder = s.linkSamples[sample];
    desk.classList.toggle('is-offline', !online);
  };
  // Bytes al azar con la forma de un paquete real: al servidor no le llega nada legible.
  const seal = () => {
    const bytes = crypto.getRandomValues(new Uint8Array(96));
    $('#link-wire').textContent = `v1:${btoa(String.fromCharCode(...bytes)).replaceAll('+', '-').replaceAll('/', '_')}`;
  };
  const show = () => {
    deskMe.setHidden(!onScreen);
    deskPeer.setHidden(!onScreen || !online);
  };
  const connect = () => {
    if (online) return;
    clearTimeout(timer);
    online = true;
    paint();
    seal();
    show();
    deskPeer.gesture('wave', 2.6, null);
    deskPeer.burst('spark', 5);
    deskPeer.say(t().linkBack, 4.2);
  };
  const cut = () => {
    if (!online) return;
    online = false;
    paint();
    deskPeer.hush();
    show();
    timer = setTimeout(connect, 2600);
  };

  for (const b of buttons) {
    b.addEventListener('click', () => {
      connect();
      act = b.dataset.peerAct;
      press(buttons, b);
      deskPeer.setBase(act);
      deskPeer.say(t().linkActs[act], 4.2);
      deskPeer.burst('spark', 4);
      paint();
      seal();
    });
  }
  $('#link-form').addEventListener('submit', (e) => {
    e.preventDefault();
    connect();
    const text = input.value.trim() || t().linkSamples[sample];
    sample = (sample + 1) % t().linkSamples.length;
    input.value = '';
    deskPeer.gesture('wave', 2.8, null);
    deskPeer.say(text, 8.5);
    deskPeer.burst('heart', 6);
    paint();
    seal();
  });
  $('#link-cut').addEventListener('click', cut);
  // Como en la app: un clic dice qué está haciendo y un doble clic abre la respuesta.
  deskPeer.addEventListener('tap', (e) => {
    e.preventDefault();
    if (e.detail.double) return input.focus();
    deskPeer.gesture('wave', 2.4, null);
    deskPeer.say(`${PEER} · ${t().linkActs[act]}`, 4.5);
    deskPeer.burst('heart', 4);
  });

  const place = () => {
    for (const [c, at] of [[deskMe, 0.27], [deskPeer, 0.72]]) {
      c.measure();
      c.teleport(c.width * at, Math.min(c.width * 0.42, c.floor * 0.56, 250));
    }
  };
  deskPeer.setBase(act);
  show();
  new ResizeObserver(place).observe(desk);
  new IntersectionObserver(([e]) => {
    onScreen = e.isIntersecting;
    if (onScreen && !deskReady) { deskReady = true; syncDesk(); }
    show();
  }, { rootMargin: '300px' }).observe(desk);
  onLangChange.push(() => { deskMe.setLang(lang); deskPeer.setLang(lang); paint(); });
  seal();
}

/* ================= Física ================= */

const done = (key) => $(`[data-try="${key}"]`).classList.add('is-done');
const readout = $('#readout');
chibi.addEventListener('height', (e) => { if (section?.id === 'fisica') readout.textContent = t().readoutHeight(e.detail); });
chibi.addEventListener('land', (e) => {
  if (e.detail >= 120) done('land');
  readout.textContent = e.detail >= 120 ? t().readoutLandHigh(e.detail) : t().readoutLandLow(e.detail);
});
chibi.addEventListener('dance', () => done('dance'));
chibi.addEventListener('pet', () => done('pet'));
chibi.addEventListener('bounce', () => done('toss'));

const DO = {
  click: () => { chibi.gesture('happy', 1.8); done('click'); },
  dance: () => chibi.dance(),
  pet: () => chibi.pet(),
  drop: () => chibi.dropFrom(300),
  // Con impulso de sobra para llegar al borde más cercano.
  toss: () => { const right = chibi.width - chibi.x; chibi.dropFrom(300, right < chibi.x ? right * 3 : chibi.x * -3); },
  'drop-akali': async () => {
    if (chibi.id !== 'drx-akali-elite') {
      $('input[value="drx-akali-elite"]').checked = true;
      await setCharacter('drx-akali-elite');
    }
    chibi.dropFrom(300);
  },
};
for (const b of $$('[data-do]')) b.addEventListener('click', () => { showChibi(); DO[b.dataset.do](); });
const POSE_PHRASE = { drinking: 'tea', jump: 'happy', sleep: null };
for (const b of $$('[data-pose]')) {
  b.addEventListener('click', () => {
    showChibi();
    const p = b.dataset.pose;
    chibi.gesture(p, 3, p in POSE_PHRASE ? POSE_PHRASE[p] : p);
    if (p === 'sleep') chibi.burst('zzz', 3);
  });
}

/* ================= Reloj de estudio ================= */

const clock = { mode: 'pomodoro', focus: 25, rest: 5, timer: 600, phase: 'focus', left: 1500, total: 1500, up: 0, running: false };
const CLOCK_PRESETS = {
  pomodoro: [[15, 3], [25, 5], [50, 10]].map(([f, r]) => ({ label: `${f}/${r}`, on: () => clock.focus === f, set: () => { clock.focus = f; clock.rest = r; } })),
  timer: [5, 10, 15, 30].map((m) => ({ label: `${m} min`, on: () => clock.timer === m * 60, set: () => { clock.timer = m * 60; } })),
  stopwatch: [],
};
const MODES = Object.keys(CLOCK_PRESETS);
const mmss = (s) => {
  const t = Math.max(0, Math.ceil(s));
  const h = Math.floor(t / 3600);
  const rest = `${String(Math.floor((t % 3600) / 60)).padStart(2, '0')}:${String(t % 60).padStart(2, '0')}`;
  return h ? `${h}:${rest}` : rest;
};

function resetClock() {
  clock.running = false;
  clock.phase = 'focus';
  clock.up = 0;
  clock.left = clock.total = clock.mode === 'timer' ? clock.timer : clock.focus * 60;
  renderClock();
}
function setClockMode(mode) {
  clock.mode = mode;
  resetClock();
  press($$('.modes button'), $(`[data-mode="${mode}"]`));
  $('#custom').hidden = mode !== 'timer';
  $('#presets').hidden = mode === 'stopwatch';
  renderPresets();
}
function renderPresets() {
  $('#presets').replaceChildren(...CLOCK_PRESETS[clock.mode].map((p) => {
    const b = el('button', { type: 'button', textContent: p.label });
    b.setAttribute('aria-pressed', p.on());
    b.addEventListener('click', () => { p.set(); resetClock(); renderPresets(); $$('#presets button').find((x) => x.textContent === p.label).focus(); });
    return b;
  }));
}
function toggleClock() {
  if (clock.mode !== 'stopwatch' && clock.left <= 0) resetClock();
  clock.running = !clock.running;
  clock.last = performance.now();
  renderClock();
}
function renderClock() {
  const s = t();
  const watch = clock.mode === 'stopwatch';
  const text = mmss(watch ? Math.floor(clock.up) : clock.left);
  const name = watch ? s.modeStopwatch : clock.mode === 'timer' ? s.modeTimer : clock.phase === 'focus' ? s.phaseFocus : s.phaseRest;
  const idle = watch ? clock.up === 0 : clock.left === clock.total;
  const progress = watch ? ((clock.up % 60) / 60) * 100 : (clock.left / clock.total) * 100;
  $('#time').textContent = text;
  $('#phase').textContent = clock.running || idle ? name : s.phaseSuffixPaused(name);
  $('#toggle').textContent = clock.running ? s.btnPause : idle ? s.btnStart : s.btnResume;
  $('#clock').classList.toggle('is-stopwatch', watch);
  for (const n of [$('#clock'), $('#hud')]) n.style.setProperty('--p', progress);
  $('#clock').style.setProperty('--a', `${progress * 3.6}deg`);
  $('#hud-time').textContent = text;
  $('#hud-phase').textContent = (clock.running || idle ? name : s.phasePaused).toUpperCase();
  renderHud();
}
function renderHud() { $('#hud').hidden = !(clock.running || (section?.id === 'estudio' && innerWidth > 820)); }
setInterval(() => {
  if (!clock.running) return;
  const now = performance.now();
  const dt = ((now - clock.last) / 1000) * ($('#fast').checked ? 60 : 1);
  clock.last = now;
  if (clock.mode === 'stopwatch') clock.up += dt;
  else {
    clock.left -= dt;
    if (clock.left <= 0) {
      if (clock.mode === 'pomodoro') {
        const focusEnded = clock.phase === 'focus';
        clock.phase = focusEnded ? 'rest' : 'focus';
        clock.left = clock.total = (focusEnded ? clock.rest : clock.focus) * 60;
        chibi.gesture(focusEnded ? 'jump' : 'study', 3, focusEnded ? 'happy' : null);
      } else {
        clock.left = 0;
        clock.running = false;
        chibi.gesture('jump', 3, 'happy');
      }
    }
  }
  renderClock();
}, 200);

for (const b of $$('.modes button')) b.addEventListener('click', () => setClockMode(b.dataset.mode));
$('#toggle').addEventListener('click', toggleClock);
$('#reset').addEventListener('click', resetClock);
$('#custom').addEventListener('submit', (e) => {
  e.preventDefault();
  const input = $('#custom-time');
  const m = input.value.trim().match(/^(\d{1,3})(?::([0-5]\d))?$/);
  const secs = m ? Number(m[1]) * 60 + Number(m[2] ?? 0) : 0;
  const ok = secs > 0 && secs <= 180 * 60;
  $('#custom-error').textContent = ok ? '' : t().customError;
  input.setAttribute('aria-invalid', !ok);
  if (!ok) return input.focus();
  clock.timer = secs;
  resetClock();
  renderPresets();
});
chibi.addEventListener('tap', (e) => {
  if (section?.id !== 'estudio') return done('click');
  e.preventDefault();
  clearTimeout(clock.tap);
  if (e.detail.double) setClockMode(MODES[(MODES.indexOf(clock.mode) + 1) % MODES.length]);
  // El primer clic de un doble clic no debe arrancar el reloj.
  else clock.tap = setTimeout(toggleClock, 350);
});

/* ================= Sonidos y ritmo ================= */

{
  // Mismas notas que src/sound.rs: [inicio, duración, frecuencia, volumen]; `decay` 0 es un corte seco.
  const SOUNDS = {
    chime: { decay: 4.2, partials: [[1, 0.72], [2, 0.22], [3, 0.06]], notes: [[0, 0.55, 523.25, 0.55], [0.14, 0.55, 659.25, 0.55], [0.28, 0.75, 783.99, 0.6], [0.44, 0.9, 1046.5, 0.5]] },
    crystal: { decay: 5.6, partials: [[1, 0.65], [2, 0.2], [4, 0.1]], notes: [[0, 0.45, 587.33, 0.45], [0.09, 0.45, 739.99, 0.45], [0.18, 0.5, 880, 0.5], [0.27, 0.55, 1174.66, 0.55], [0.38, 0.75, 1479.98, 0.45]] },
    zen: { decay: 2.1, partials: [[1, 0.78], [2.756, 0.14], [0.5, 0.08]], notes: [[0, 1.55, 392, 0.65], [0.02, 1.4, 784, 0.22], [0.55, 1.15, 523.25, 0.4]] },
    retro: { decay: 0, partials: [[1, 0.75], [3, 0.2], [5, 0.08]], notes: [[0, 0.11, 523.25, 0.36], [0.11, 0.11, 659.25, 0.36], [0.22, 0.11, 783.99, 0.36], [0.35, 0.38, 1046.5, 0.42]] },
  };
  const buttons = $$('#sounds button');
  const volume = $('#volume');
  let audio, out, sound = 'chime';
  const play = () => {
    audio ??= new AudioContext();
    audio.resume();
    out?.disconnect();
    out = new GainNode(audio, { gain: volume.valueAsNumber / 100 });
    out.connect(audio.destination);
    const { decay, partials, notes } = SOUNDS[sound];
    for (const [start, length, freq, level] of notes) {
      const at = audio.currentTime + 0.02 + start;
      for (const [ratio, amount] of partials) {
        const env = new GainNode(audio, { gain: 0 });
        env.gain.setValueAtTime(0, at);
        env.gain.linearRampToValueAtTime(level * amount, at + 0.01);
        if (decay) env.gain.setTargetAtTime(0, at + 0.01, 1 / decay);
        else env.gain.setValueAtTime(level * amount, at + length - 0.025);
        env.gain.linearRampToValueAtTime(0, at + length);
        const osc = new OscillatorNode(audio, { frequency: freq * ratio });
        osc.connect(env).connect(out);
        osc.start(at);
        osc.stop(at + length);
      }
    }
  };
  for (const b of buttons) b.addEventListener('click', () => { sound = b.dataset.sound; press(buttons, b); play(); });
  volume.addEventListener('input', () => { $('#volume-out').textContent = volume.value; });
  volume.addEventListener('change', play);

  const PACE_SECS = [3, 6, 10, 30, 60, 120, 180, 300];
  const pace = $('#pace');
  let timer;
  const paint = () => {
    const name = t().paceNames[pace.value];
    $('#pace-out').textContent = name;
    pace.setAttribute('aria-valuetext', name);
  };
  const act = () => {
    if (section?.id !== 'estudio' || document.hidden || clock.running) return;
    chibi.gesture(['wave', 'wink', 'happy', 'snack', 'drinking'][Math.floor(Math.random() * 5)], 1.8, null);
  };
  pace.addEventListener('input', paint);
  pace.addEventListener('change', () => {
    clearInterval(timer);
    timer = setInterval(act, PACE_SECS[pace.value] * 1000);
    act();
  });
  onLangChange.push(paint);
}

/* ================= Paletas ================= */

const THEMES = {
  dark: 'Oscuro (Midnight)', light: 'Claro (Porcelana)', sakura: 'Sakura', lavender: 'Lavanda', matcha: 'Menta (Matcha)', ocean: 'Océano',
};
const root = document.documentElement;

function setTheme(id, origin) {
  const apply = () => {
    root.dataset.theme = id;
    store.set('chibi-theme', id);
    $('meta[name=theme-color]').content = getComputedStyle(document.body).backgroundColor;
    $(`#palettes input[value="${id}"]`).checked = true;
    press($$('#start-themes button'), $(`#start-themes [data-theme="${id}"]`));
  };
  if (!origin || !document.startViewTransition || reduced.matches) return apply();
  const r = origin.getBoundingClientRect();
  const x = r.left + r.width / 2, y = r.top + r.height / 2;
  const radius = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
  document.startViewTransition(apply).ready.then(() => {
    root.animate(
      { clipPath: [`circle(0 at ${x}px ${y}px)`, `circle(${radius}px at ${x}px ${y}px)`] },
      { duration: 650, easing: 'cubic-bezier(.16,1,.3,1)', pseudoElement: '::view-transition-new(root)' },
    );
  }).catch(() => { /* transición interrumpida por otra: la paleta ya se aplicó */ });
}

const palettes = el('div', { className: 'palette-list' });
$('#palettes').append(palettes);
for (const [id, name] of Object.entries(THEMES)) {
  const dots = el('span', { className: 'dots' });
  for (const v of ['surface', 'hover', 'border', 'accent', 'text']) {
    const i = el('i');
    i.style.background = `var(--${v})`;
    dots.append(i);
  }
  const card = el('label', {},
    el('input', { type: 'radio', name: 'theme', value: id }),
    el('span', { className: 'mini', textContent: t().paletteMini }), dots, el('b', {}, el('span', { textContent: name }), icon('check')));
  card.dataset.theme = id;
  palettes.append(card);
  const quick = el('button', { type: 'button', title: name });
  quick.dataset.theme = id;
  quick.setAttribute('aria-label', name);
  quick.addEventListener('click', () => setTheme(id, quick));
  $('#start-themes').append(quick);
}
onLangChange.push(() => {
  for (const card of $$('#palettes label')) {
    const id = card.dataset.theme;
    const name = t().themes[id] ?? THEMES[id];
    $('.mini', card).textContent = t().paletteMini;
    $('b span', card).textContent = name;
  }
  for (const b of $$('#start-themes button')) {
    const name = t().themes[b.dataset.theme] ?? THEMES[b.dataset.theme];
    b.title = name;
    b.setAttribute('aria-label', name);
  }
});
palettes.addEventListener('change', (e) => setTheme(e.target.value, e.target.closest('label')));
setTheme(root.dataset.theme in THEMES ? root.dataset.theme : 'dark');

/* ================= Rendimiento ================= */

{
  // Rias tiene 27 sprites: con sus reflejos son las 54 imágenes de la línea base.
  const files = [...new Set(STATES.map((s) => CHARACTERS.rias.sprites[s.key]))];
  const cells = $('#cells');
  for (let n = 0; n < 54; n++) {
    const cell = el('i', {}, el('img', { src: sprite('rias', files[n % 27]), alt: '', width: 64, height: 64, loading: 'lazy' }));
    cell.style.setProperty('--n', n);
    if (n === 0) cell.className = 'in-start in-lru';
    else if (n >= 4 && n < 12) cell.className = 'in-lru'; // las 8 últimas de 12 poses
    cells.append(cell);
  }
  const RAM_VALUES = { before: 54, start: 0.33, lru: 2.93 };
  const buttons = $$('#ram-modes button');
  let shown = 54, frame, ramMode = 'before';
  const show = (mode) => {
    ramMode = mode;
    const value = RAM_VALUES[mode];
    const [delta, note] = t().ramInfo[mode];
    cells.dataset.ram = mode;
    press(buttons, buttons.find((b) => b.dataset.ram === mode));
    $('#ram-delta').textContent = delta;
    $('#ram-note').textContent = note;
    cancelAnimationFrame(frame);
    const from = shown, t0 = performance.now();
    const count = (now) => {
      const p = reduced.matches ? 1 : Math.min(1, Math.max(0, now - t0) / 700);
      shown = p === 1 ? value : from + (value - from) * (1 - (1 - p) ** 4);
      $('#ram-value').textContent = comma(shown, 2);
      if (p < 1) frame = requestAnimationFrame(count);
    };
    count(t0);
  };
  let touched = false;
  for (const b of buttons) b.addEventListener('click', () => { touched = true; show(b.dataset.ram); });
  const io = new IntersectionObserver(([e]) => {
    if (!e.isIntersecting) return;
    io.disconnect();
    setTimeout(() => touched || show('start'), 1200);
  }, { threshold: 0.6 });
  io.observe(cells);

  const presetButtons = $$('#perf-presets button');
  let activePreset = 'balanceado';
  const setPreset = (name) => {
    activePreset = name;
    chibi.preset = name;
    press(presetButtons, presetButtons.find((b) => b.dataset.preset === name));
    $('#preset-facts').textContent = t().presetFacts[name];
    for (const b of $$('[data-fps]')) {
      const fps = PRESETS[name][b.dataset.fps] ?? 0;
      const lane = b.previousElementSibling;
      b.textContent = `${fps} FPS`;
      lane.style.setProperty('--steps', fps * 2);
      lane.classList.toggle('is-still', !fps);
    }
  };
  for (const b of presetButtons) b.addEventListener('click', () => setPreset(b.dataset.preset));
  setPreset('balanceado');
  onLangChange.push(() => {
    const [delta, note] = t().ramInfo[ramMode];
    $('#ram-delta').textContent = delta;
    $('#ram-note').textContent = note;
    $('#ram-value').textContent = comma(RAM_VALUES[ramMode], 2);
    $('#preset-facts').textContent = t().presetFacts[activePreset];
  });
  let lastPaint = 0;
  chibi.addEventListener('fps', (e) => {
    const now = performance.now();
    if (section?.id !== 'rendimiento' || (e.detail && now - lastPaint < 400)) return;
    lastPaint = now;
    $('#live-fps').textContent = e.detail;
  });
}

/* ================= Crear ================= */

const stateGrid = $('#state-grid');
let shownState = 'idle';
function renderStates() {
  const c = chibi.character;
  const cardFor = (s) => {
    const own = c.own.includes(s.key);
    const file = c.sprites[s.key];
    const eventText = STATE_EVENTS[lang]?.[s.key] ?? s.event;
    $('#state-card').replaceChildren(
      el('img', { src: sprite(chibi.id, file), alt: `${c.name}, ${file}`, width: 210, height: 210 }),
      el('b', { textContent: s.key }),
      el('p', { textContent: `${eventText}.` }),
      el('p', { textContent: s.fallback.length ? t().stateFallback(s.fallback) : t().stateRequired }),
      el('p', { textContent: own ? '' : t().stateMissing(c.name, file) }),
    );
  };
  stateGrid.replaceChildren(...STATES.map((s) => {
    const own = c.own.includes(s.key);
    const b = el('button', { type: 'button', title: s.key, className: own ? '' : 'is-fallback' },
      el('img', { src: sprite(chibi.id, c.sprites[s.key]), alt: '', width: 80, height: 80, loading: 'lazy' }));
    b.setAttribute('aria-label', own ? s.key : `${s.key}, usa un reemplazo`);
    b.setAttribute('aria-pressed', s.key === shownState);
    b.addEventListener('click', () => { shownState = s.key; press($$('button', stateGrid), b); cardFor(s); });
    return b;
  }));
  cardFor(STATES.find((s) => s.key === shownState));
}

$('#wipe input').addEventListener('input', (e) => $('#wipe').style.setProperty('--cut', `${e.target.value}%`));

{
  const { frames } = CHARACTERS['drx-akali-elite'].animations.dance;
  const now = $('.film-now img');
  const strip = frames.map((f) => el('img', { src: sprite('drx-akali-elite', f), alt: '', width: 92, height: 92, loading: 'lazy' }));
  $('.film-strip').append(...strip);
  const range = $('#anim-fps');
  let i = 0, timer;
  const paint = () => {
    now.src = strip[i].src;
    strip.forEach((s, n) => s.classList.toggle('is-now', n === i));
  };
  const run = () => {
    clearInterval(timer);
    $('#anim-fps-out').textContent = comma(range.valueAsNumber, 1);
    $('#anim-code').textContent = `[animations]\ndance = { frames = [\n${frames.map((f) => `  "sprites/${f}.png",`).join('\n')}\n], fps = ${range.valueAsNumber.toFixed(1)} }`;
    if (!reduced.matches) timer = setInterval(() => { if (!document.hidden) { i = (i + 1) % frames.length; paint(); } }, 1000 / range.valueAsNumber);
  };
  range.addEventListener('input', () => { if (reduced.matches) { i = (i + 1) % frames.length; paint(); } run(); });
  paint();
  run();
}

async function copy(text, button) {
  const label = button.dataset.label ??= button.textContent;
  try {
    await navigator.clipboard.writeText(text);
    button.textContent = t().copied;
  } catch {
    button.textContent = t().copyFailed;
  }
  clearTimeout(button.timer);
  button.timer = setTimeout(() => { button.textContent = label; }, 2200);
}
document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-copy]');
  if (b) copy($(`#${b.dataset.copy}`).textContent, b);
});

{
  const form = $('#maker');
  const DEFAULT_POSES = new Set(['idle', 'blink', 'wave', 'walk', 'happy', 'sleep', 'drag', 'study']);
  const PHRASES = ['intro', 'happy', 'pet', 'drag', 'dance', 'hard_land'];
  $('#pose-list').append(...[...STATES.map((s) => s.key), 'hard_land'].map((key) =>
    el('label', { className: 'check' },
      el('input', { type: 'checkbox', name: 'pose', value: key, checked: DEFAULT_POSES.has(key), disabled: key === 'idle' }),
      el('span', { textContent: key }))));
  let toml = '', id = '';
  const highlight = (line) => {
    if (line.startsWith('[')) return el('span', { className: 'tok-head', textContent: line });
    const at = line.indexOf(' = ');
    if (at < 0) return line;
    return el('span', {}, el('span', { className: 'tok-key', textContent: line.slice(0, at + 3) }), el('span', { className: 'tok-str', textContent: line.slice(at + 3) }));
  };
  const render = () => {
    const f = form.elements;
    const poses = $$('[name=pose]:checked', form).map((i) => i.value);
    toml = buildToml({
      name: f.name.value.trim(), author: f.author.value.trim(), description: f.description.value.trim(),
      size: f.size.value, musicSilent: f.musicSilent.checked, dance: f.danceAnim.checked, poses,
      phrases: Object.fromEntries(PHRASES.map((k) => [k, f[k].value])),
    });
    id = slug(f.name.value);
    $('#size-out').textContent = f.size.value;
    $('#pose-count').textContent = poses.length;
    $('#toml-path').textContent = `characters/${id}/character.toml`;
    $('#toml').replaceChildren(...toml.trimEnd().split('\n').flatMap((l) => [highlight(l), '\n']));
  };
  form.addEventListener('input', render);
  form.addEventListener('submit', (e) => e.preventDefault());
  // La chibi prueba en voz alta la frase recién escrita.
  form.addEventListener('change', (e) => {
    const line = e.target.matches('textarea') && e.target.value.split('\n').find((l) => l.trim());
    if (line) chibi.say(line.trim());
  });
  $('#copy-toml').addEventListener('click', (e) => copy(toml, e.currentTarget));
  $('#save-toml').addEventListener('click', () => {
    const url = URL.createObjectURL(new Blob([toml], { type: 'application/toml' }));
    el('a', { href: url, download: 'character.toml' }).click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  });
  render();
}

/* ================= Documentación ================= */

{
  const tabs = $$('[role=tab]');
  const open = (tab, focus) => {
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute('aria-selected', on);
      t.tabIndex = on ? 0 : -1;
      $(`#${t.getAttribute('aria-controls')}`).hidden = !on;
    }
    if (focus) tab.focus();
  };
  for (const [i, t] of tabs.entries()) {
    t.addEventListener('click', () => { open(t); history.replaceState(null, '', `#${t.getAttribute('aria-controls')}`); });
    t.addEventListener('keydown', (e) => {
      const to = { ArrowDown: i + 1, ArrowRight: i + 1, ArrowUp: i - 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      open(tabs[(to + tabs.length) % tabs.length], true);
    });
  }
  // Cada tema se puede enlazar: #doc-link, #doc-calendario…
  const fromHash = () => {
    const tab = tabs.find((t) => `#${t.getAttribute('aria-controls')}` === location.hash);
    if (!tab) return;
    open(tab);
    $('#docs').scrollIntoView();
  };
  addEventListener('hashchange', fromHash);
  addEventListener('load', fromHash);
}

/* ================= Descargas ================= */

{
  const cta = $('#cta');
  const label = $('#cta-label');
  const note = $('#cta-note');
  const picker = $('#platform');
  const distros = $$('#distro button');
  const winModes = $$('#win-mode button');
  const detected = detectPlatform(navigator);
  const fileName = (url) => decodeURIComponent(url.split('/').pop());
  const ext = (url) => url.match(/\.(pkg\.tar\.zst|\w+)$/)[0];

  let release = null;
  let chosen = Boolean(detected);
  let distro = 'ubuntu';
  let winMode = 'windows';
  const platform = () => (picker.value === 'linux' ? distro : picker.value === 'windows' ? winMode : picker.value);
  const say = (text) => { for (const n of [note, $('#dl-status')]) n.textContent = text; };

  function paintChoice() {
    $('#win-mode').hidden = picker.value !== 'windows';
    for (const b of winModes) b.setAttribute('aria-pressed', String(b.dataset.win === winMode));
    $('#distro').hidden = picker.value !== 'linux';
    for (const b of distros) b.setAttribute('aria-pressed', String(b.dataset.distro === distro));
    if (!release || !chosen) {
      if (!chosen) {
        label.textContent = t().ctaMobile;
        note.textContent = t().ctaNoteMobile;
      }
      return;
    }
    const url = downloadFor(platform(), release.assets);
    label.textContent = t().ctaVersion(release.version);
    cta.href = url ?? '#descargar';
    note.textContent = url ? fileName(url) : t().ctaNoteUnavailable;
  }

  function renderReleaseGrid() {
    if (!release) return;
    paintChoice();
    for (const name of Object.keys(PLATFORMS)) {
      const list = $(`.dl [data-platform="${name}"]`);
      if (!list) continue;
      if (name === 'windows') {
        const instUrl = downloadFor('windows', release.assets);
        const portUrl = downloadFor('windows_portable', release.assets);
        const items = [];
        if (instUrl) {
          items.push(el('li', {}, el('a', { href: instUrl, title: fileName(instUrl) },
            el('span', { textContent: t().winInstallerBtn(ext(instUrl)) }))));
        }
        if (portUrl && portUrl !== instUrl) {
          items.push(el('li', {}, el('a', { href: portUrl, title: fileName(portUrl) },
            el('span', { textContent: t().winPortableBtn(ext(portUrl)) }))));
        }
        list.replaceChildren(...(items.length ? items : [el('li', {}, el('p', { textContent: t().dlUnavailable }))]));
        continue;
      }
      const url = downloadFor(name, release.assets);
      const text = url && (list.closest('[data-os=linux]') ? ext(url) : t().dlBtn(ext(url)));
      list.replaceChildren(el('li', {}, url
        ? el('a', { href: url, title: fileName(url) }, el('span', { textContent: text }))
        : el('p', { textContent: t().dlUnavailable })));
    }
    if (release.assets.sha256sums) {
      $('#sums').href = release.assets.sha256sums;
      $('#sums-line').hidden = false;
    }
    $('#dl-status').textContent = t().dlStatusReady(release.version);
  }

  if (detected) {
    if (detected in { windows: 1, macos: 1 }) picker.value = detected;
    else { picker.value = 'linux'; distro = detected; }
    $(`.dl [data-platform="${detected}"]`).closest('article').classList.add('is-yours');
  }
  paintChoice();
  onLangChange.push(() => (release ? renderReleaseGrid() : paintChoice()));

  picker.addEventListener('change', () => { chosen = true; paintChoice(); });
  for (const b of winModes) b.addEventListener('click', () => { winMode = b.dataset.win; chosen = true; paintChoice(); });
  for (const b of distros) b.addEventListener('click', () => { distro = b.dataset.distro; paintChoice(); });

  // El archivo baja sin salir de la página, aunque se pulse antes de conocer la versión.
  document.addEventListener('click', async (e) => {
    const link = e.target.closest('#cta, .dl a');
    if (!link) return;
    const started = (url) => say(url.endsWith('.zip') ? t().dlStatusStartedZip(fileName(url)) : t().dlStatusStartedBin(fileName(url)));
    if (!link.hash) return started(link.href);
    if (link === cta && (release || !chosen)) return; // sin archivo que bajar, lleva a la sección
    e.preventDefault();
    const wanted = link.closest('[data-platform]')?.dataset.platform ?? platform();
    say(t().dlStatusPrep);
    try { await ready; } catch { return say(t().dlStatusFail); }
    const url = downloadFor(wanted, release.assets);
    if (!url) return say(t().ctaNoteUnavailable);
    started(url);
    location.href = url;
  });

  const ready = latestRelease().then((latest) => {
    release = latest;
    renderReleaseGrid();
  });
  ready.catch(() => say(t().dlStatusFail));
}

/* ================= Barra de tareas e idioma ================= */

function syncStartLinks() {
  $('.start-links').replaceChildren(...$$('#apps a, .bar-get').map((a) => a.cloneNode(true)));
}
syncStartLinks();
$('.start-links').addEventListener('click', () => $('#start').hidePopover());

function setDocked(docked) {
  chibi.setHidden(docked);
  const dock = $('#dock');
  const action = docked ? t().dockShow : t().dockHide;
  dock.classList.toggle('is-docked', docked);
  dock.setAttribute('aria-label', action);
  $('#dock-label').textContent = action;
  store.set('chibi-docked', docked ? '1' : '');
}
function showChibi() { if (chibi.hidden) setDocked(false); }
$('#dock').addEventListener('click', () => setDocked(!chibi.hidden));

const tellTime = () => { $('#now').textContent = new Date().toLocaleTimeString(lang, { hour: '2-digit', minute: '2-digit' }); };
tellTime();
setInterval(tellTime, 10000);

function setLang(next, persist = true) {
  if (!LANGS.includes(next)) return;
  lang = next;
  chibi.setLang(next);
  if (persist) store.set('chibi-lang', next);
  const s = t();
  document.documentElement.lang = next;
  document.title = s.metaTitle;
  const desc = $('meta[name="description"]');
  if (desc) desc.content = s.metaDesc;
  for (const n of $$('[data-i18n]')) {
    const val = s[n.dataset.i18n];
    if (typeof val === 'string') {
      n.textContent = val;
      if (n.dataset.label) delete n.dataset.label;
    }
  }
  for (const n of $$('[data-i18n-html]')) {
    const val = s[n.dataset.i18nHtml];
    if (typeof val === 'string') n.innerHTML = val;
  }
  for (const n of $$('[data-i18n-ph]')) {
    const val = s[n.dataset.i18nPh];
    if (typeof val === 'string') n.placeholder = val;
  }
  for (const n of $$('[data-i18n-aria]')) {
    const val = s[n.dataset.i18nAria];
    if (typeof val === 'string') n.setAttribute('aria-label', val);
  }
  const panels = s.docsPanels ?? ES_DOCS_PANELS;
  for (const [id, html] of Object.entries(panels)) {
    const panel = $(`#${id}`);
    if (panel) panel.innerHTML = html;
  }
  for (const b of $$('[data-lang]')) b.setAttribute('aria-pressed', String(b.dataset.lang === next));
  syncStartLinks();
  renderClock();
  updateLandNote(chibi.id);
  renderStates();
  setDocked(chibi.hidden);
  tellTime();
  for (const fn of onLangChange) fn();
  if (persist) chibi.gesture('wave', 2.2, 'intro', { talk: 4.5 });
}

for (const b of $$('[data-lang]')) {
  b.addEventListener('click', () => setLang(b.dataset.lang, true));
}

/* ================= Arranque ================= */

setClockMode('pomodoro');
paintName(chibi.id);
$('#dock img').src = sprite(chibi.id, 'idle');
setLang(lang, false);
if (store.get('chibi-docked')) setDocked(true);
await chibi.setCharacter(chibi.id);
await document.fonts.ready;
fitName();
chibi.measure();
onScroll();
