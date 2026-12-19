import { type Options, request } from './client';

export interface Release {
  version: string;
  /** Markdown, em inglês. */
  notes: string;
  published: string;
}

export interface Updates {
  current: string;
  /** Mais novas que a instalada, da mais nova para a mais antiga. */
  releases: Release[];
  installing: string | null;
  failed: { version: string; detail: string } | null;
}

export const updatesApi = {
  show: (options?: Options) => request<Updates>('GET', '/updates', options),
  start: (version: string) => request<Updates>('POST', '/updates', { body: { version } }),
};

let active = false;

/**
 * Enquanto o painel se atualiza, perder a sessão é o esperado: ele reiniciou. A página precisa ser
 * recarregada inteira, porque a que está aberta ainda é da versão anterior.
 */
export const updating = {
  get active() {
    return active;
  },
  start() {
    active = true;
  },
  stop() {
    active = false;
  },
  reload() {
    location.reload();
  },
};
