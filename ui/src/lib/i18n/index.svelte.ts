import type { Settings } from '../api';
import { en } from './en';
import { fr, type Dict } from './fr';

class I18n {
  choice = $state<Settings['language']>('auto');
  /** Moves once a minute, so that "2 minutes ago" stays true. */
  now = $state(Date.now());
  lang = $derived<'fr' | 'en'>(
    this.choice === 'auto' ? (navigator.language.toLowerCase().startsWith('fr') ? 'fr' : 'en') : this.choice,
  );
  t = $derived<Dict>(this.lang === 'fr' ? fr : en);

  #numbers = $derived([0, 1, 2].map((d) => new Intl.NumberFormat(this.lang, { maximumFractionDigits: d })));
  #percent = $derived(new Intl.NumberFormat(this.lang, { style: 'percent', maximumFractionDigits: 0 }));
  #percentFine = $derived(new Intl.NumberFormat(this.lang, { style: 'percent', maximumFractionDigits: 1 }));
  #date = $derived(new Intl.DateTimeFormat(this.lang, { dateStyle: 'short', timeStyle: 'short' }));
  #age = $derived(new Intl.RelativeTimeFormat(this.lang, { numeric: 'auto' }));
  collator = $derived(new Intl.Collator(this.lang, { numeric: true, sensitivity: 'base' }));

  number(n: number): string {
    return this.#numbers[0]!.format(n);
  }
  /** Decimal units, three significant digits. */
  bytes(n: number): string {
    let unit = 0;
    let v = n;
    while (v >= 999.5 && unit < 5) {
      v /= 1000;
      unit++;
    }
    const digits = unit === 0 || v >= 99.95 ? 0 : v >= 9.995 ? 1 : 2;
    return `${this.#numbers[digits]!.format(v)}\u00a0${this.t.units[unit]}`;
  }
  /** A size of which only a part is known. */
  atLeast(n: number): string {
    return `≥\u00a0${this.bytes(n)}`;
  }
  /** Never says 100 % for something that is not full, nor 0 % for something that exists. */
  percent(ratio: number): string {
    if (ratio > 0 && ratio < 0.001) return `<\u00a0${this.#percentFine.format(0.001)}`;
    if (ratio > 0 && ratio < 0.0995) return this.#percentFine.format(ratio);
    return this.#percent.format(ratio < 1 ? Math.min(ratio, 0.99) : 1);
  }
  date(ms: number): string {
    return this.#date.format(ms);
  }
  age(ms: number): string {
    const seconds = Math.min(0, (ms - this.now) / 1000);
    for (const [unit, size] of [['year', 31_557_600], ['month', 2_629_800], ['day', 86_400], ['hour', 3600], ['minute', 60]] as const) {
      if (-seconds >= size * 0.99) return this.#age.format(Math.round(seconds / size), unit);
    }
    return this.t.justNow;
  }
  duration(seconds: number): string {
    const s = Math.max(1, Math.round(seconds));
    const minutes = Math.round(s / 60);
    return s < 60 ? this.t.duration(0, 0, s) : this.t.duration(Math.floor(minutes / 60), minutes % 60, 0);
  }
}

export const i18n = new I18n();
setInterval(() => (i18n.now = Date.now()), 60_000);
