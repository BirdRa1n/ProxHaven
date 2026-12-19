import i18next from 'i18next';
import { currentLanguage } from './index';

const EMPTY = '–';

const number = (value: number, digits: number) =>
  new Intl.NumberFormat(currentLanguage(), { maximumFractionDigits: digits }).format(value);

type Value = number | null | undefined;
const missing = (value: Value): value is null | undefined => value == null || !Number.isFinite(value);

/** Números, datas e durações no idioma atual. Valor ausente vira traço, nunca zero. */
export const fmt = {
  /** Recebe uma fração: 0,154 → 15,4%. */
  percent(value: Value) {
    if (missing(value)) return EMPTY;
    const percent = value * 100;
    return `${number(percent, percent >= 20 ? 0 : 1)}%`;
  },
  bytes(value: Value) {
    if (missing(value)) return EMPTY;
    const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
    let unit = 0;
    let scaled = value;
    while (scaled >= 1000 && unit < units.length - 1) {
      scaled /= 1024;
      unit += 1;
    }
    return `${number(scaled, scaled >= 100 || unit < 2 ? 0 : 1)} ${units[unit]}`;
  },
  rate(value: Value) {
    return missing(value) ? EMPTY : `${fmt.bytes(value)}/s`;
  },
  list(items: string[]) {
    return new Intl.ListFormat(currentLanguage()).format(items);
  },
  duration(seconds: number) {
    const [unit, count] =
      seconds >= 86400
        ? ['day', Math.floor(seconds / 86400)]
        : seconds >= 3600
          ? ['hour', Math.floor(seconds / 3600)]
          : ['minute', Math.max(1, Math.floor(seconds / 60))];
    return i18next.t(`unit.${unit}`, { count: Number(count) });
  },
  /** Recebe milissegundos. */
  date(timestamp: number) {
    return new Intl.DateTimeFormat(currentLanguage(), { dateStyle: 'long' }).format(timestamp);
  },
  /** Dia e hora, para períodos de mais de um dia. Recebe milissegundos. */
  moment(timestamp: number) {
    return new Intl.DateTimeFormat(currentLanguage(), { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }).format(timestamp);
  },
  /** Recebe milissegundos. */
  time(timestamp: number) {
    return new Intl.DateTimeFormat(currentLanguage(), { hour: '2-digit', minute: '2-digit' }).format(timestamp);
  },
};
