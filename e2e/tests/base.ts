import { readFileSync } from 'node:fs';
import { test as base, expect, type Page } from '@playwright/test';

type Tree = { [key: string]: string | Tree };
const read = (language: string): Tree =>
  JSON.parse(readFileSync(new URL(`../../frontend/src/i18n/${language}.json`, import.meta.url), 'utf8'));
const texts: Record<string, Tree> = { 'pt-BR': read('pt-BR'), 'en-US': read('en'), 'es-MX': read('es') };

export type Translate = (key: string, values?: Record<string, string | number>) => string;

export const test = base.extend<{ t: Translate; noErrors: void }>({
  t: async ({ locale }, use) => {
    await use((key, values = {}) => {
      const text = key.split('.').reduce<string | Tree | undefined>((o, k) => (typeof o === 'object' ? o[k] : undefined), texts[locale!]);
      if (typeof text !== 'string') throw new Error(`texto ausente: ${key}`);
      return text.replace(/{{(\w+)}}/g, (_, name: string) => String(values[name]));
    });
  },
  // Qualquer erro de script ou bloqueio da política de conteúdo reprova o cenário.
  noErrors: [
    async ({ page }, use) => {
      const errors: string[] = [];
      page.on('pageerror', (e) => errors.push(e.message));
      page.on('console', (m) => {
        // O navegador registra toda resposta 401 ou 404, inclusive as esperadas.
        if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text());
      });
      await use();
      expect(errors).toEqual([]);
    },
    { auto: true },
  ],
});

export { expect };

export async function fillLogin(page: Page, t: Translate, user: string, password = 'senha-de-teste') {
  await page.getByLabel(t('login.user')).fill(user);
  await page.getByLabel(t('login.password')).fill(password);
  await page.getByLabel(t('login.realm')).selectOption('pve');
  await page.getByRole('button', { name: t('login.submit'), exact: true }).click();
}

/** `root@pam`, com o segundo fator: entra já com as áreas protegidas liberadas. */
export async function loginRoot(page: Page, t: Translate, path = '/') {
  await page.goto(path);
  await page.getByLabel(t('login.user')).fill('root');
  await page.getByLabel(t('login.password')).fill('senha-de-teste');
  await page.getByLabel(t('login.realm')).selectOption('pam');
  await page.getByRole('button', { name: t('login.submit'), exact: true }).click();
  await page.getByLabel(t('login.code')).fill('123456');
  await page.getByRole('button', { name: t('login.verify') }).click();
  await expect(page.getByRole('navigation', { name: t('nav.label') })).toBeVisible();
}

export async function login(page: Page, t: Translate, path = '/', user = 'admin') {
  await page.goto(path);
  await fillLogin(page, t, user);
  await expect(page.getByRole('navigation', { name: t('nav.label') })).toBeVisible();
}
