import i18next from 'i18next';
import { initReactI18next, useTranslation } from 'react-i18next';
import en from './en.json';
import es from './es.json';
import ptBR from './pt-BR.json';

export const LANGUAGES = ['pt-BR', 'en', 'es'] as const;
export type Language = (typeof LANGUAGES)[number];

const STORAGE_KEY = 'proxhaven.language';

const isLanguage = (value: unknown): value is Language => LANGUAGES.includes(value as Language);

/** Primeiro idioma do navegador que o painel oferece; se nenhum servir, inglês. */
export function detectLanguage(preferred: readonly string[]): Language {
  for (const tag of preferred) {
    const base = tag.toLowerCase().split('-')[0];
    const match = LANGUAGES.find((language) => language.toLowerCase().split('-')[0] === base);
    if (match) return match;
  }
  return 'en';
}

export function currentLanguage(): Language {
  return isLanguage(i18next.language) ? i18next.language : 'en';
}

export function setLanguage(language: string) {
  if (!isLanguage(language)) return;
  void i18next.changeLanguage(language);
  document.documentElement.lang = language;
  localStorage.setItem(STORAGE_KEY, language);
}

const saved = localStorage.getItem(STORAGE_KEY);
void i18next.use(initReactI18next).init({
  resources: { 'pt-BR': { translation: ptBR }, en: { translation: en }, es: { translation: es } },
  lng: isLanguage(saved) ? saved : detectLanguage(navigator.languages),
  fallbackLng: 'en',
  // O React já trata o texto; escapar aqui duplicaria os caracteres.
  interpolation: { escapeValue: false },
  initAsync: false,
});
document.documentElement.lang = currentLanguage();

export function useT() {
  return useTranslation().t;
}
