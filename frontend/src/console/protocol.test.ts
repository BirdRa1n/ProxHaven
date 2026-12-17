import { expect, test } from 'vitest';
import { input, resize } from './protocol';

test('terminal messages count bytes, not characters', () => {
  expect(input('ls\r')).toBe('0:3:ls\r');
  expect(input('ação')).toBe('0:6:ação');
  expect(resize(120, 40)).toBe('1:120:40:');
});
