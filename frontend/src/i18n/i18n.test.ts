import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';
import en from './en.json';
import es from './es.json';
import { detectLanguage, setLanguage } from './index';
import { fmt } from './format';
import ptBR from './pt-BR.json';

type Tree = { [key: string]: string | Tree };

function flatten(tree: Tree, prefix = ''): Record<string, string> {
  return Object.assign(
    {},
    ...Object.entries(tree).map(([k, v]) => (typeof v === 'string' ? { [prefix + k]: v } : flatten(v, `${prefix}${k}.`))),
  );
}

const all = { 'pt-BR': flatten(ptBR), en: flatten(en), es: flatten(es) };
const variables = (text: string) => [...text.matchAll(/{{(\w+)}}/g)].map((m) => m[1]).sort();

test('same_keys_in_all_languages', () => {
  const reference = Object.keys(all['pt-BR']).sort();
  for (const [language, texts] of Object.entries(all)) {
    expect(Object.keys(texts).sort(), language).toEqual(reference);
    for (const [key, text] of Object.entries(texts)) {
      expect(text.trim(), `${language} ${key}`).not.toBe('');
      expect(variables(text), `${language} ${key}`).toEqual(variables(all['pt-BR'][key]!));
    }
  }
  for (const key of reference.filter((k) => k.endsWith('_one'))) {
    expect(reference).toContain(key.replace(/_one$/, '_other'));
  }
});

test('every_error_code_is_translated', () => {
  const source = readFileSync('../crates/web/src/error.rs', 'utf8');
  const codes = [...source.matchAll(/"([a-z_]+(?:\.[a-z_]+)?)"\)/g)].map((m) => m[1]!);
  expect(codes.length).toBeGreaterThanOrEqual(16);
  const contract = readFileSync('../crates/protocol/src/network.rs', 'utf8');
  const network = [...contract.matchAll(/"(network\.[a-z_]+)"/g)].map((m) => m[1]!);
  expect(network.length).toBeGreaterThanOrEqual(25);
  const tools = [...readFileSync('../crates/protocol/src/tools.rs', 'utf8').matchAll(/=> "([a-z]+\.[a-z_]+)"/g)].map((m) => m[1]!);
  expect(tools.length).toBeGreaterThanOrEqual(25);
  for (const code of [...codes, ...network, ...tools, 'offline']) {
    for (const [language, texts] of Object.entries(all)) {
      expect(texts[`errors.${code}`], `${language} ${code}`).toBeTruthy();
    }
  }
});

test('detects_language', () => {
  expect(detectLanguage(['pt-PT'])).toBe('pt-BR');
  expect(detectLanguage(['es-MX'])).toBe('es');
  expect(detectLanguage(['fr'])).toBe('en');
  expect(detectLanguage(['fr', 'es'])).toBe('es');
  expect(detectLanguage([])).toBe('en');
});

test('formats_by_language', () => {
  const shown = (['pt-BR', 'en', 'es'] as const).map((language) => {
    setLanguage(language);
    return [fmt.percent(0.154), fmt.bytes(1.5 * 2 ** 30), fmt.duration(2 * 86400 + 5)];
  });
  expect(shown).toEqual([
    ['15,4%', '1,5 GB', '2 dias'],
    ['15.4%', '1.5 GB', '2 days'],
    ['15,4%', '1,5 GB', '2 días'],
  ]);
});

test('missing values are never zero', () => {
  expect(fmt.percent(null)).toBe('–');
  expect(fmt.bytes(null)).toBe('–');
  expect(fmt.percent(0)).toBe('0%');
});

test('durations use the largest unit', () => {
  expect([30, 60, 3600, 7300, 86400].map(fmt.duration)).toEqual(['1 minuto', '1 minuto', '1 hora', '2 horas', '1 dia']);
});

test('page language follows the choice', () => {
  setLanguage('es');
  expect(document.documentElement.lang).toBe('es');
  expect(localStorage.getItem('proxhaven.language')).toBe('es');
});
