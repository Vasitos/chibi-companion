// Genera el character.toml del formulario. Función pura para poder probarla en Node.

// JSON.stringify produce una cadena básica de TOML válida, salvo por U+007F.
const str = (s) => JSON.stringify(String(s).replace(/\u007f/g, ''));
const list = (items) => `[${items.map(str).join(', ')}]`;

/** Misma regla que `validate_id` en src/chibipack.rs. */
export function slug(name) {
  const id = name
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 64)
    .replace(/^-+|-+$/g, '');
  return id || 'mi-chibi';
}

export function buildToml(d) {
  const out = [
    `name = ${str(d.name || 'Mi Chibi')}`,
    `author = ${str(d.author || 'Tu Nombre')}`,
    `version = ${str(d.version || '1.0.0')}`,
    `description = ${str(d.description)}`,
    `default_size = ${d.size}`,
    `music_silent = ${d.musicSilent}`,
    '',
    '[sprites]',
    ...d.poses.map((k) => `${k} = "sprites/${k}.png"`),
  ];
  if (d.dance) {
    out.push('', '[animations]', 'dance = { frames = ["sprites/dance_1.png", "sprites/dance_2.png"], fps = 4.5 }');
  }
  const phrases = Object.entries(d.phrases)
    .map(([k, text]) => [k, text.split('\n').map((l) => l.trim()).filter(Boolean)])
    .filter(([, lines]) => lines.length);
  if (phrases.length) out.push('', '[phrases]', ...phrases.map(([k, lines]) => `${k} = ${list(lines)}`));
  return out.join('\n') + '\n';
}
