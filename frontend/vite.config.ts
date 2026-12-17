import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react()],
  build: {
    target: 'es2022',
    // A política de conteúdo não aceita recursos embutidos como data: em scripts e fontes.
    assetsInlineLimit: 0,
  },
  server: {
    proxy: { '/api': { target: 'https://localhost:8787', secure: false, ws: true } },
  },
  test: {
    environment: 'jsdom',
    setupFiles: './src/test/setup.ts',
    restoreMocks: true,
  },
});
