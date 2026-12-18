/** Endereço seguro para abrir, ou nada quando não é uma página. O WG Manager guarda só o domínio. */
export function webAddress(url: string): string | undefined {
  if (/^https?:\/\//i.test(url)) return url;
  return /^[\w-]+(\.[\w-]+)+(\/|$)/.test(url) ? `https://${url}` : undefined;
}
