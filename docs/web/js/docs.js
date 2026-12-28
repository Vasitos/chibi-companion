import { STATES } from './states.js';
import { buildToml, slug } from './toml.js';
import { LANGS, STRINGS, detectLang } from './i18n.js';

const $ = (s, root = document) => root.querySelector(s);
const $$ = (s, root = document) => [...root.querySelectorAll(s)];
const el = (tag, props = {}, ...kids) => {
  const n = Object.assign(document.createElement(tag), props);
  n.append(...kids);
  return n;
};
const press = (list, active) => list.forEach((b) => b.setAttribute('aria-pressed', b === active));

const savedLang = (() => { try { return localStorage.getItem('chibi-lang'); } catch { return null; } })();
let lang = LANGS.includes(savedLang) ? savedLang : detectLang(navigator);
const t = () => STRINGS[lang];
const ES_DOCS_PANELS = Object.fromEntries($$('[role=tabpanel]').map((p) => [p.id, p.innerHTML]));

let activeArchNode = 'catalog';
let activeSim = null;
let activeAiProvider = 'pollinations';

function renderAiGuide() {
  const s = t();
  const guide = s.aiGuides?.[activeAiProvider];
  if (!guide) return;
  $('#ai-guide-title').textContent = guide.title;
  $('#ai-guide-summary').textContent = guide.summary;
  const ol = $('#ai-guide-steps');
  ol.replaceChildren(...guide.steps.map((step) => el('li', { textContent: step })));
  $('#ai-guide-snippet').textContent = guide.snippet;
  const link = $('#ai-guide-link');
  link.href = guide.portalUrl;
  link.textContent = guide.portalLabel;
  $('#ai-guide-copy').dataset.copyValue = guide.copyUrl;
}

function renderArchDetail() {
  const s = t();
  const detail = s.archDetails?.[activeArchNode];
  if (detail) {
    $('#arch-detail-title').textContent = detail.title;
    $('#arch-detail-body').textContent = detail.body;
  }
  const simOut = $('#arch-sim-out');
  if (activeSim && s.archSimResults?.[activeSim]) {
    const res = s.archSimResults[activeSim];
    simOut.textContent = res.text;
    simOut.className = `arch-sim-out ${res.ok ? 'ok' : 'deny'}`;
  } else {
    simOut.textContent = s.archSimDefault;
    simOut.className = 'arch-sim-out';
  }
}

const applyLanguage = (code, save = true) => {
  if (!LANGS.includes(code)) return;
  lang = code;
  document.documentElement.lang = code;
  if (save) try { localStorage.setItem('chibi-lang', code); } catch {}
  const s = t();
  if (s.docsPageTitle) document.title = `${s.docsPageTitle} — Chibi Companion`;
  for (const n of $$('[data-i18n]')) if (n.dataset.i18n in s) n.textContent = s[n.dataset.i18n];
  for (const n of $$('[data-i18n-html]')) if (n.dataset.i18nHtml in s) n.innerHTML = s[n.dataset.i18nHtml];
  for (const n of $$('[data-i18n-ph]')) if (n.dataset.i18nPh in s) n.placeholder = s[n.dataset.i18nPh];
  for (const n of $$('[data-i18n-aria]')) if (n.dataset.i18nAria in s) n.setAttribute('aria-label', s[n.dataset.i18nAria]);
  // Translate all 7 documentation tab panels cleanly across ES / EN / JA
  const panels = s.docsPanels ?? ES_DOCS_PANELS;
  for (const p of $$('[role=tabpanel]')) if (p.id in panels) p.innerHTML = panels[p.id];
  press($$('#lang-switch button'), $(`#lang-switch [data-lang="${code}"]`));
  renderArchDetail();
  renderAiGuide();
};

for (const b of $$('#lang-switch button')) {
  b.addEventListener('click', () => applyLanguage(b.dataset.lang));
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

// Interactive AI Provider setup guides
{
  const aiBtns = $$('#ai-guide-flow .arch-node');
  for (const btn of aiBtns) {
    btn.addEventListener('click', () => {
      activeAiProvider = btn.dataset.ai;
      press(aiBtns, btn);
      renderAiGuide();
    });
  }
  $('#ai-guide-copy').addEventListener('click', (e) => {
    const val = e.currentTarget.dataset.copyValue || 'https://text.pollinations.ai/v1';
    copy(val, e.currentTarget);
  });
}

// Interactive Microkernel Architecture diagram & simulator
{
  const nodes = $$('#arch-flow .arch-node');
  const clearSimHighlight = () => nodes.forEach((n) => n.classList.remove('is-allowed', 'is-blocked'));
  for (const node of nodes) {
    node.addEventListener('click', () => {
      activeArchNode = node.dataset.arch;
      activeSim = null;
      clearSimHighlight();
      press(nodes, node);
      renderArchDetail();
    });
  }
  for (const btn of $$('#arch-sim button')) {
    btn.addEventListener('click', () => {
      activeSim = btn.dataset.sim;
      clearSimHighlight();
      const sandbox = $('#arch-flow [data-arch="sandbox"]');
      const engine = $('#arch-flow [data-arch="engine"]');
      if (activeSim === 'blocked') {
        activeArchNode = 'sandbox';
        press(nodes, sandbox);
        sandbox.classList.add('is-blocked');
      } else {
        activeArchNode = 'engine';
        press(nodes, engine);
        sandbox.classList.add('is-allowed');
        engine.classList.add('is-allowed');
      }
      renderArchDetail();
    });
  }
}

// Tabs
{
  const tabs = $$('[role=tab]');
  const open = (tab, focus) => {
    for (const tabBtn of tabs) {
      const on = tabBtn === tab;
      tabBtn.setAttribute('aria-selected', on);
      tabBtn.tabIndex = on ? 0 : -1;
      $(`#${tabBtn.getAttribute('aria-controls')}`).hidden = !on;
    }
    if (focus) tab.focus();
  };
  for (const [i, tabBtn] of tabs.entries()) {
    tabBtn.addEventListener('click', () => {
      open(tabBtn);
      history.replaceState(null, '', `#${tabBtn.getAttribute('aria-controls')}`);
    });
    tabBtn.addEventListener('keydown', (e) => {
      const to = { ArrowDown: i + 1, ArrowRight: i + 1, ArrowUp: i - 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      open(tabs[(to + tabs.length) % tabs.length], true);
    });
  }
  const fromHash = () => {
    const tab = tabs.find((tabBtn) => `#${tabBtn.getAttribute('aria-controls')}` === location.hash);
    if (!tab) return;
    open(tab);
    $('#docs').scrollIntoView();
  };
  addEventListener('hashchange', fromHash);
  addEventListener('load', fromHash);
}

// character.toml generator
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
  $('#copy-toml').addEventListener('click', (e) => copy(toml, e.currentTarget));
  $('#save-toml').addEventListener('click', () => {
    const url = URL.createObjectURL(new Blob([toml], { type: 'application/toml' }));
    el('a', { href: url, download: 'character.toml' }).click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  });
  render();
}

applyLanguage(lang, false);
