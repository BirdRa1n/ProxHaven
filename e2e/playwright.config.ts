import { defineConfig } from '@playwright/test';

const sizes = { computador: { width: 1440, height: 900 }, celular: { width: 390, height: 844 } };

export default defineConfig({
  testDir: 'tests',
  // Todos os cenários usam o mesmo Proxmox simulado, então rodam um por vez.
  workers: 1,
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  reporter: 'list',
  timeout: 30_000,
  expect: { timeout: 10_000 },
  use: {
    baseURL: process.env.PROXHAVEN_URL,
    ignoreHTTPSErrors: true,
    channel: process.env.E2E_CHANNEL,
    screenshot: 'only-on-failure',
  },
  projects: [
    ...(['pt-BR', 'en-US', 'es-MX'] as const).flatMap((locale) =>
      Object.entries(sizes).map(([name, viewport]) => ({ name: `${locale} ${name}`, use: { locale, viewport, colorScheme: 'dark' as const } })),
    ),
    // O tema claro só muda as cores: basta conferir as telas em um idioma.
    ...Object.entries(sizes).map(([name, viewport]) => ({
      name: `pt-BR claro ${name}`,
      testMatch: 'a11y.spec.ts',
      use: { locale: 'pt-BR', viewport, colorScheme: 'light' as const },
    })),
  ],
});
