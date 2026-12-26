// La chibi flotante. Reproduce en el navegador las reglas de src/state.rs: mismas constantes de
// gravedad, péndulo, caricia, baile y aterrizaje, y mismos perfiles de cuadros por segundo.
import { CHARACTERS } from './characters.js';
import { CHARACTER_PHRASES, STRINGS } from './i18n.js';

const GRAVITY = 1650; // px/s²
const HIGH_DROP_PX = 120;
const PET_DISTANCE = 150;
const DOUBLE_CLICK_MS = 340;
const DRAG_THRESHOLD_PX = 6;

export const PRESETS = {
  eco: { active: 30, idle: 12, sleep: 8, effects: false },
  balanceado: { active: 60, idle: 20, sleep: 15, effects: true },
  fluido: { active: 60, idle: 30, sleep: 15, effects: true },
};

const LIVELY = new Set(['music', 'gaming']);
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const pick = (items) => items[Math.floor(Math.random() * items.length)];

export class Chibi extends EventTarget {
  id = 'drx-akali-elite';
  lang = 'es';
  preset = 'balanceado';
  base = 'idle';
  hidden = false;
  x = 0;
  height = 0;
  size = 195;
  #target = { x: 0, size: 195 };
  #mode = 'base'; // base | walk | drag | fall | gesture
  #gesture = null;
  #time = 0;
  #stateTime = 0;
  #vx = 0;
  #vy = 0;
  #fallFrom = 0;
  #tilt = 0;
  #tiltVel = 0;
  #dragVel = 0;
  #dragX = 0;
  #squash = { x: 1, y: 1, tx: 1, ty: 1 };
  #flip = 1;
  #hop = 0;
  #blinkAt = 3;
  #particleAt = 0;
  #petDistance = 0;
  #petCooldown = 0;
  #lastHoverX = null;
  #clicks = [];
  #bubbleUntil = 0;
  #images = new Map();
  #drawn = '';
  #lastFrame = 0;
  #lastTick = 0;
  #frames = [];
  #pointer = null;
  #raf = 0;
  #box = {};

  /** `sideBubble`: en el teléfono, la burbuja va al lado para no tapar el texto de la página. */
  constructor(layer, { sideBubble = true } = {}) {
    super();
    this.sideBubble = sideBubble;
    const $ = (s) => layer.querySelector(s);
    this.layer = layer;
    this.body = $('.chibi');
    this.canvas = $('canvas');
    this.ctx = this.canvas.getContext('2d');
    this.hit = $('.chibi-hit');
    this.shadow = $('.chibi-shadow');
    this.overhead = $('.overhead');
    this.bubble = $('.bubble');
    this.#bindPointer();
    this.measure();
    document.addEventListener('visibilitychange', () => this.#wake());
  }

  get character() { return CHARACTERS[this.id]; }

  measure() {
    this.width = this.layer.clientWidth;
    this.floor = this.layer.clientHeight;
  }

  setLang(lang) {
    this.lang = lang;
    this.hit.setAttribute('aria-label', STRINGS[lang].chibiHit(this.character.name));
  }

  async setCharacter(id) {
    this.id = id;
    this.setLang(this.lang);
    this.#drawn = '';
    await this.#image('idle').decode().catch(() => {});
    // Las poses más usadas quedan listas para que el primer gesto no parpadee.
    for (const k of ['blink', 'walk', 'happy', 'drag', 'shy', 'hard_land']) this.#image(this.character.sprites[k]);
    for (const f of this.character.animations.dance?.frames ?? []) this.#image(f);
    this.#wake();
  }

  /** Coloca a la chibi en el acto, sin caminar. */
  teleport(x, size) {
    this.#target = { x, size };
    this.x = x;
    this.size = size;
    this.#wake();
  }

  /** Camina hasta `x` y ajusta su tamaño. */
  goTo(x, size) {
    this.#target = { x, size };
    if (this.#mode === 'drag' || this.#mode === 'fall') return;
    if (reduced.matches || this.hidden) return this.teleport(x, size);
    if (Math.abs(x - this.x) > 24) this.#enter('walk');
    this.#wake();
  }

  setBase(pose) {
    if (this.base === pose) return;
    this.base = pose;
    this.#image(this.character.sprites[pose]);
    this.#wake();
  }

  setHidden(hidden) {
    this.hidden = hidden;
    this.layer.classList.toggle('is-hidden', hidden);
    if (!hidden && this.#target.x) this.teleport(this.#target.x, this.#target.size);
    this.#wake();
  }

  /** Un gesto temporal: 'happy', 'dance', 'wave'… con una frase opcional de su character.toml. */
  gesture(name, seconds = 2.2, phrase = name, { talk = 3.2, ambient = false } = {}) {
    if (this.#mode === 'drag' || this.#mode === 'fall') return;
    this.#gesture = { name, until: seconds };
    this.#enter('gesture');
    this.#kick(name === 'hard_land' ? [1.34, 0.68] : [1.14, 0.86]);
    if (phrase) this.sayPhrase(phrase, talk, ambient);
    if (name === 'shy') this.burst('heart', 6);
    if (name === 'happy' || name === 'jump') this.burst('spark', 5);
    if (name === 'hard_land') this.burst('spark', 7);
  }

  sayPhrase(key, seconds, ambient) {
    const lines = CHARACTER_PHRASES[this.lang]?.[this.id]?.[key] ?? this.character.phrases[key];
    if (lines?.length) this.say(pick(lines), seconds, ambient);
  }

  /** `ambient`: lo dice por su cuenta, así que no se anuncia a los lectores de pantalla. */
  say(text, seconds = 3.2, ambient = false) {
    this.bubble.setAttribute('aria-live', ambient ? 'off' : 'polite');
    this.bubble.textContent = text;
    this.bubble.classList.add('is-open');
    this.#bubbleUntil = this.#time + seconds;
    this.#wake();
  }

  get talking() { return this.#bubbleUntil > 0; }

  hush() {
    this.#bubbleUntil = 0;
    this.bubble.classList.remove('is-open');
  }

  /** Alternativa a arrastrar: la sube y la suelta, con impulso lateral `vx` (px/s) si se pide. */
  dropFrom(px, vx = 0) {
    if (this.#mode === 'drag') return;
    this.height = Math.min(px, this.floor - this.size * 0.9);
    this.#startFall(vx);
  }

  burst(kind, n) {
    if (reduced.matches || !PRESETS[this.preset].effects || this.hidden) return;
    for (let i = 0; i < n; i++) {
      const p = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      p.setAttribute('class', `particle is-${kind}`);
      p.innerHTML = `<use href="#i-${kind}"/>`;
      p.style.left = `${this.x + (Math.random() - 0.5) * this.size * 0.5}px`;
      p.style.bottom = `${this.height + this.size * (kind === 'spark' ? 0.2 + Math.random() * 0.4 : 0.62)}px`;
      this.layer.append(p);
      const dx = (Math.random() - 0.5) * this.size * 0.7;
      const dy = -this.size * (0.25 + Math.random() * 0.35);
      p.animate(
        [
          { transform: 'translate(-50%, 0) scale(.3)', opacity: 0 },
          { transform: `translate(calc(-50% + ${dx * 0.5}px), ${dy * 0.5}px) scale(1)`, opacity: 1, offset: 0.35 },
          { transform: `translate(calc(-50% + ${dx}px), ${dy}px) scale(.8)`, opacity: 0 },
        ],
        { duration: 1000 + Math.random() * 600, delay: i * 45, easing: 'cubic-bezier(.16,1,.3,1)', fill: 'both' },
      ).finished.finally(() => p.remove());
    }
  }

  #emit(type, detail) { this.dispatchEvent(new CustomEvent(type, { detail })); }

  #enter(mode) {
    this.#mode = mode;
    this.#stateTime = 0;
    this.#hop = 0;
    if (mode !== 'gesture') this.#gesture = null;
    this.#wake();
  }

  #kick([x, y]) {
    if (reduced.matches) return;
    this.#squash.x = x;
    this.#squash.y = y;
  }

  #image(file) {
    const src = `./assets/characters/${this.id}/${file}.webp`;
    let img = this.#images.get(src);
    if (!img) {
      img = new Image(512, 512);
      img.onload = () => this.#wake();
      img.src = src;
      this.#images.set(src, img);
    }
    return img;
  }

  /* ---------- Bucle ---------- */

  #wake() {
    if (this.hidden || document.hidden) {
      cancelAnimationFrame(this.#raf);
      this.#raf = 0;
      this.#frames = [];
      this.#emit('fps', 0);
    } else if (!this.#raf) {
      this.#lastFrame = this.#lastTick = performance.now();
      this.#raf = requestAnimationFrame(this.#loop);
    }
  }

  #targetFps() {
    const p = PRESETS[this.preset];
    const lively =
      this.#mode !== 'base' || LIVELY.has(this.base) ||
      Math.abs(this.size - this.#target.size) > 0.5 || Math.abs(this.#squash.x - 1) > 0.02;
    if (lively) return p.active;
    return this.base === 'sleep' ? p.sleep : p.idle;
  }

  #loop = (now) => {
    this.#raf = requestAnimationFrame(this.#loop);
    const elapsed = now - this.#lastFrame;
    const interval = 1000 / this.#targetFps();
    if (elapsed < interval - 3) return;
    // Conserva el sobrante para que 20 FPS sean 20 y no 15 en una pantalla de 60 Hz.
    this.#lastFrame = elapsed > interval * 3 ? now : this.#lastFrame + interval;
    this.#tick(Math.min((now - this.#lastTick) / 1000, 1));
    this.#lastTick = now;
    this.#render();

    this.#frames.push(now);
    while (this.#frames[0] <= now - 1000) this.#frames.shift();
    this.#emit('fps', this.#frames.length);
  };

  #tick(clock) {
    const s = this.#squash;
    const still = reduced.matches;
    // Como en la app: el reloj usa el tiempo real y la física, pasos cortos y estables.
    const dt = Math.min(clock, 0.05);
    this.#time += clock;
    this.#stateTime += clock;
    this.#petCooldown = Math.max(0, this.#petCooldown - clock);
    this.#petDistance = Math.max(0, this.#petDistance - clock * 110);
    if (this.#bubbleUntil && this.#time > this.#bubbleUntil) this.hush();

    const k = 1 - Math.exp(-12 * dt);
    s.x += (s.tx - s.x) * k;
    s.y += (s.ty - s.y) * k;
    s.tx = s.ty = 1;
    this.size += (this.#target.size - this.size) * (1 - Math.exp(-7 * dt));

    const t = this.#stateTime;
    if (this.#mode !== 'drag' && this.#mode !== 'fall') this.#tilt *= Math.exp(-8 * dt);

    switch (this.#mode) {
      case 'walk': {
        const dx = this.#target.x - this.x;
        // En la app va a 76–205 px/s; aquí acelera en trayectos largos para llegar antes que el scroll.
        const step = Math.max(185, Math.abs(dx) * 2.6) * dt;
        this.#flip = dx < 0 ? -1 : 1;
        const bounce = Math.abs(Math.sin(t * 11));
        this.#hop = bounce * 11;
        if (Math.abs(dx) <= step) {
          this.x = this.#target.x;
          this.#flip = 1;
          this.#enter('base');
        } else this.x += Math.sign(dx) * step;
        break;
      }
      case 'drag': {
        // Péndulo amortiguado que cuelga del punto de agarre y se mueve por inercia.
        const step = Math.max(dt, 0.001);
        const vel = clamp((this.x - this.#dragX) / step, -3200, 3200);
        const before = this.#dragVel;
        this.#dragX = this.x;
        this.#dragVel += (vel - this.#dragVel) * (1 - Math.exp(-24 * dt));
        const accel = clamp((this.#dragVel - before) / step, -26000, 26000);
        const restoring = -78 * Math.sin(this.#tilt * Math.PI / 180) * 180 / Math.PI;
        const torque = clamp(accel * 0.022 + this.#dragVel * 0.145, -1900, 1900);
        this.#tiltVel = clamp(this.#tiltVel + (restoring - 4 * this.#tiltVel + torque) * dt, -560, 560);
        this.#tilt += this.#tiltVel * dt;
        if (Math.abs(this.#tilt) > 44) {
          this.#tilt = Math.sign(this.#tilt) * 44;
          if (this.#tilt * this.#tiltVel > 0) this.#tiltVel *= -0.35;
        }
        const swing = Math.min(1, Math.abs(this.#tiltVel) / 420 + Math.abs(this.#dragVel) / 2200);
        s.tx = 1 - swing * 0.055;
        s.ty = 1 + swing * 0.075;
        break;
      }
      case 'fall': {
        this.#vy += GRAVITY * dt;
        this.height -= this.#vy * dt;
        this.x += this.#vx * dt;
        this.#vx *= Math.exp(-1.8 * dt);
        const inside = this.#insideX(this.x);
        if (inside !== this.x) {
          this.x = inside;
          this.#vx *= -0.55;
          this.#kick([0.86, 1.14]);
          this.#emit('bounce');
        }
        this.#tilt += (clamp(this.#vx * 0.028, -22, 22) - this.#tilt) * (1 - Math.exp(-7 * dt));
        if (this.height <= 0) this.#land();
        break;
      }
      case 'gesture': {
        const g = this.#gesture;
        if (g.name === 'dance' && !still) {
          const phase = t * 7.2;
          const beat = Math.abs(Math.sin(phase));
          this.#hop = beat * 14;
          this.#tilt = Math.sin(phase) * 9;
          s.tx = 1 + (1 - beat) * 0.07;
          s.ty = 1 - (1 - beat) * 0.07;
          this.#every(0.45, () => this.burst('note', 1));
        } else if (g.name === 'hard_land' && !still) {
          this.#tilt = Math.sin(t * 26) * 6.5 * Math.exp(-t * 2.2);
        } else if (g.name === 'angry' && !still) {
          this.#tilt = Math.sin(t * 34) * 2.4;
        }
        if (t >= g.until) this.#afterAction();
        break;
      }
      default:
        if (still) break;
        if (this.base === 'music') {
          const beat = Math.abs(Math.sin(this.#time * 4));
          this.#hop = beat * 5;
          this.#tilt = Math.sin(this.#time * 4) * 3;
          this.#every(0.9, () => this.burst('note', 1));
        } else if (this.base === 'gaming') {
          this.#tilt = Math.sin(this.#time * 5) * 1.6;
        } else {
          this.#hop = 0;
          s.ty = 1 + Math.sin(this.#time * 2) * 0.014;
          if (this.base === 'sleep') this.#every(1.6, () => this.burst('zzz', 1));
        }
    }
  }

  #every(seconds, fn) {
    if (this.#time < this.#particleAt) return;
    this.#particleAt = this.#time + seconds;
    fn();
  }

  #afterAction() {
    this.#enter('base');
    if (Math.abs(this.#target.x - this.x) > 24 && !this.#placedByUser) this.goTo(this.#target.x, this.#target.size);
  }

  #placedByUser = false;

  #insideX(x) { return clamp(x, this.size * 0.3, this.width - this.size * 0.3); }

  #startFall(vx = 0) {
    this.#fallFrom = this.height;
    this.#vx = vx;
    // Lanzada a ras del suelo, da un saltito.
    this.#vy = this.height <= 4 && Math.abs(vx) > 320 ? -220 : 0;
    this.#enter('fall');
  }

  #land() {
    this.height = 0;
    this.#vx = 0;
    this.#vy = 0;
    this.#mode = 'base';
    const from = Math.round(this.#fallFrom);
    this.#emit('land', from);
    if (from >= HIGH_DROP_PX && this.character.phrases.hard_land) {
      this.gesture('hard_land', 2.4);
    } else {
      this.#kick([1.22, 0.78]);
      this.burst('spark', 3);
      this.#afterAction();
    }
  }

  /* ---------- Dibujo ---------- */

  #currentFile() {
    const { sprites, animations } = this.character;
    const anim = (key) => {
      const a = animations[key];
      return a && PRESETS[this.preset].effects && !reduced.matches
        ? a.frames[Math.floor(this.#stateTime * a.fps) % a.frames.length]
        : null;
    };
    if (this.#mode === 'drag' || this.#mode === 'fall') return sprites[this.#mode];
    if (this.#mode === 'walk') return anim('walk') ?? sprites.walk;
    if (this.#mode === 'gesture') {
      const { name } = this.#gesture;
      return anim(name) ?? (name === 'dance' ? (animations.dance?.frames[0] ?? sprites.happy) : sprites[name]);
    }
    if (this.base === 'idle' && !reduced.matches) {
      if (this.#time > this.#blinkAt + 0.14) this.#blinkAt = this.#time + 2.6 + Math.random() * 3;
      if (this.#time > this.#blinkAt) return sprites.blink;
    }
    return sprites[this.base];
  }

  #render() {
    const file = this.#currentFile();
    const key = `${this.id}/${file}`;
    if (key !== this.#drawn) {
      const img = this.#image(file);
      if (img.complete && img.naturalWidth) {
        this.ctx.clearRect(0, 0, 512, 512);
        this.ctx.drawImage(img, 0, 0, 512, 512);
        this.#drawn = key;
      }
    }
    const { size, x, height } = this;
    const { top, foot } = this.character;
    const s = this.#squash;
    const footPx = foot * size;
    if (this.#box.size !== size) {
      this.body.style.width = this.body.style.height = `${size}px`;
      this.#box.size = size;
    }
    this.body.style.transform = `translate3d(${x - size / 2}px, ${footPx - height}px, 0)`;
    // En el aire cuelga de donde la agarras; en el suelo se apoya en los pies (ese origen está en el CSS).
    const pivot = this.#mode === 'drag' ? '50% 14%' : '';
    if (this.#box.pivot !== pivot) this.canvas.style.transformOrigin = this.#box.pivot = pivot;
    this.canvas.style.transform =
      `translateY(${-this.#hop}px) rotate(${this.#tilt}deg) scale(${s.x * this.#flip}, ${s.y})`;
    this.shadow.style.transform = `translate3d(${x - 50}px, 0, 0) scale(${(size / 200) * clamp(1 - height / 500, 0.35, 1)})`;
    this.shadow.style.opacity = clamp(1 - height / 420, 0.15, 1);

    const over = this.overhead;
    const w = over.offsetWidth;
    const beside = this.sideBubble && this.width <= 820 && x > this.width * 0.55;
    if (this.#box.beside !== beside) over.classList.toggle('is-beside', this.#box.beside = beside);
    const left = beside ? Math.max(8, x - size * 0.3 - w - 8) : clamp(x - w / 2, 8, this.width - w - 8);
    const above = height + (beside ? size * 0.34 : size * (1 - top - foot) + 14 + this.#hop);
    const up = Math.min(above, this.floor - over.offsetHeight - 8);
    over.style.transform = `translate3d(${left}px, ${-up}px, 0)`;
    over.style.setProperty('--tail', `${clamp(x - left, 22, w - 22)}px`);
  }

  /* ---------- Puntero y teclado ---------- */

  #bindPointer() {
    const hit = this.hit;
    hit.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      hit.setPointerCapture(e.pointerId);
      this.#pointer = { sx: e.clientX, sy: e.clientY, dx: this.x - e.clientX, h0: this.height };
    });
    hit.addEventListener('pointermove', (e) => {
      const p = this.#pointer;
      if (!p) return e.pointerType === 'mouse' && this.#hover(e);
      if (this.#mode !== 'drag') {
        if (Math.hypot(e.clientX - p.sx, e.clientY - p.sy) < DRAG_THRESHOLD_PX) return;
        this.#tiltVel = this.#dragVel = 0;
        this.#dragX = this.x;
        this.#enter('drag');
        this.#placedByUser = true;
        this.layer.classList.add('is-dragging');
        this.sayPhrase('drag', 2);
        this.#emit('drag');
      }
      this.x = this.#insideX(e.clientX + p.dx);
      this.height = clamp(p.h0 + p.sy - e.clientY, 0, this.floor - this.size * 0.9);
      this.#emit('height', Math.round(this.height));
    });
    const release = (e) => {
      const p = this.#pointer;
      this.#pointer = null;
      if (this.#mode === 'drag') {
        this.layer.classList.remove('is-dragging');
        this.#startFall(clamp(this.#dragVel * 0.42, -860, 860));
      } else if (p && e.type === 'pointerup') this.#tap(e.timeStamp);
    };
    hit.addEventListener('pointerup', release);
    hit.addEventListener('pointercancel', release);
    hit.addEventListener('pointerleave', () => { this.#lastHoverX = null; });
    // detail === 0: activado con teclado o lector de pantalla; el ratón ya pasó por pointerup.
    hit.addEventListener('click', (e) => e.detail === 0 && this.#tap(e.timeStamp));
  }

  #hover(e) {
    const r = this.body.getBoundingClientRect();
    if (e.clientY > r.top + r.height * 0.58 || this.#petCooldown > 0) {
      this.#lastHoverX = null;
      return;
    }
    if (this.#lastHoverX !== null) {
      const d = Math.abs(e.clientX - this.#lastHoverX);
      if (d > 1 && d < 60) this.#petDistance += d;
      if (this.#petDistance >= PET_DISTANCE) this.pet();
    }
    this.#lastHoverX = e.clientX;
  }

  pet() {
    this.#petDistance = 0;
    this.#petCooldown = 2.4;
    this.gesture('shy', 2.4, 'pet');
    this.#emit('pet');
  }

  dance() {
    this.gesture('dance', 3.6);
    this.#emit('dance');
  }

  #tap(at) {
    this.#clicks = this.#clicks.filter((c) => at - c < 1800);
    const double = at - (this.#clicks.at(-1) ?? -Infinity) < DOUBLE_CLICK_MS;
    this.#clicks.push(at);
    // En la sección de estudio, los clics controlan el reloj, igual que en la app.
    const event = new CustomEvent('tap', { cancelable: true, detail: { double } });
    if (!this.dispatchEvent(event)) return;
    if (this.#clicks.length >= 6) {
      this.#clicks = [];
      this.gesture('angry', 2.8);
    } else if (double) this.dance();
    else if (this.base === 'peek') this.gesture('surprised', 2.2, 'peek_caught');
    else this.gesture('happy', 1.8);
  }

  /** Olvida dónde la dejó el visitante; la siguiente sección vuelve a decidir su sitio. */
  releasePlacement() { this.#placedByUser = false; }
}
