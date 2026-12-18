import react from 'eslint-plugin-react';
import hooks from 'eslint-plugin-react-hooks';
import ts from 'typescript-eslint';

export default ts.config(
  ...ts.configs.recommended,
  { files: ['src/**/*.{ts,tsx}'], plugins: { 'react-hooks': hooks }, rules: { 'react-hooks/rules-of-hooks': 'error', 'react-hooks/exhaustive-deps': 'error' } },
  {
    files: ['src/**/*.tsx'],
    ignores: ['src/**/*.test.tsx', 'src/test/**'],
    plugins: { react },
    settings: { react: { version: 'detect' } },
    // Todo texto visível vem dos arquivos de idioma.
    rules: { 'react/jsx-no-literals': ['error', { allowedStrings: ['ProxHaven', '–'] }] },
  },
);
