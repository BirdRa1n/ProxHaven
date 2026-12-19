export const join = (dir: string, name: string) => (dir === '/' ? `/${name}` : `${dir}/${name}`);
export const nameOf = (path: string) => path.slice(path.lastIndexOf('/') + 1) || '/';
export const parentOf = (path: string) => path.slice(0, path.lastIndexOf('/')) || '/';

/** `/etc/pve` → a raiz, `etc` e `pve`, cada um com o caminho até ele. */
export function crumbs(path: string) {
  const names = path.split('/').filter(Boolean);
  return [{ name: '/', path: '/' }, ...names.map((name, i) => ({ name, path: `/${names.slice(0, i + 1).join('/')}` }))];
}

/** Permissões como no `chmod`: 420 → `644`. */
export const octal = (mode: number) => (mode & 0o7777).toString(8).padStart(3, '0');

/**
 * O campo de texto do navegador só guarda `\n`. Para o arquivo não mudar inteiro ao salvar, o fim de
 * linha do Windows é posto de volta. `null`: o arquivo mistura os dois, e salvar mudaria linhas não tocadas.
 */
export function lineEnding(text: string): '\n' | '\r\n' | null {
  if (!text.includes('\r')) return '\n';
  return text.replaceAll('\r\n', '').match(/[\r\n]/) ? null : '\r\n';
}
