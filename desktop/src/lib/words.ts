// Two-language strings. words.json is exported from the Python tables; words-extra.json holds the
// tables that are not plain {key: {en, zh}} (scam cover, tour steps, help keys, languages).
import W from './words.json';
import X from './words-extra.json';

export type Lang = 'en' | 'zh';

/** Running on a Mac (WebKit there reports "Macintosh"). */
export const isMac = typeof navigator !== 'undefined' && /Macintosh|Mac OS X/.test(navigator.userAgent);
type Pair = { en: string; zh: string };
type Table = Record<string, Pair>;

const tables: Record<string, Table> = {
  '': W.words as Table,
  vs: W['voice_setup.W'] as Table,
  set: W['settings_window.L'] as Table,
  tour: W['tour.W'] as Table,
  tray: W['tray.W'] as Table,
  st: W['selftest.W'] as Table,
  cover: X.cover as Table,
};

export type Values = Record<string, string | number>;

/** Python str.format-style fill of {name} placeholders. */
export function fill(text: string, values?: Values): string {
  if (!values) return text;
  return text.replace(/\{(\w+)\}/g, (m, k: string) => (k in values ? String(values[k]) : m));
}

/**
 * t('ask_alo', lang) for words.py; prefixes pick the other tables:
 * 'vs.' voice setup, 'set.' settings, 'tour.', 'tray.', 'st.' self-test, 'cover.' scam cover.
 * Unknown keys return the key itself (and warn), so a typo never blanks a window.
 */
export function t(key: string, lang: Lang, values?: Values): string {
  const dot = key.indexOf('.');
  let ns = '';
  let k = key;
  if (dot > 0 && key.slice(0, dot) in tables) {
    ns = key.slice(0, dot);
    k = key.slice(dot + 1);
  }
  // the Mac has its own wording where Windows is described ("the speaker by the clock")
  const pair = (isMac && tables[ns][k + '_mac']) || tables[ns][k];
  if (!pair) {
    console.warn('missing string', key);
    return key;
  }
  return fill(lang === 'zh' ? pair.zh : pair.en, values);
}

export function has(key: string): boolean {
  const dot = key.indexOf('.');
  if (dot > 0 && key.slice(0, dot) in tables) return key.slice(dot + 1) in tables[key.slice(0, dot)];
  return key in tables[''];
}

export const tourSteps = X.tour_steps as { face: string; title: Pair; text: Pair }[];
type HelpKey = { value: string; en: string; zh: string; en_mac?: string; zh_mac?: string; mac?: boolean };
/** The help keys this computer offers, with the Mac's names (Right Option instead of Right Ctrl). */
export const helpKeys = (X.help_keys as HelpKey[])
  .filter((k) => !isMac || k.mac)
  .map((k) => (isMac ? { value: k.value, en: k.en_mac ?? k.en, zh: k.zh_mac ?? k.zh } : { value: k.value, en: k.en, zh: k.zh }));
export const languages = X.languages as { value: string; en: string; zh: string }[];
export const pageKeys = X.page_keys as Record<string, string[]>;

export function pick(p: { en: string; zh: string }, lang: Lang): string {
  return lang === 'zh' ? p.zh : p.en;
}

/** words.setting(): the family's language choice -> 'zh' | 'auto' | 'en'. */
export function setting(value: string): 'zh' | 'en' | 'auto' {
  const v = (value || '').trim().toLowerCase();
  if (['zh', 'zh-cn', 'chinese', 'mandarin', '中文', '普通话'].includes(v)) return 'zh';
  if (v === 'auto') return 'auto';
  return 'en';
}

export function hasChinese(text: string): boolean {
  return /[㐀-鿿豈-﫿]/.test(text);
}

/** voice_setup.last_setup_text: "3/3 2026-12-13" -> "Last setup: heard 3 of 3, 13 Dec". */
export function lastSetupText(last: string, lang: Lang): string {
  const m = /^(\d)\/(\d) (\d{4})-(\d{2})-(\d{2})$/.exec((last || '').trim());
  if (!m) return '';
  const mo = parseInt(m[4], 10);
  const d = parseInt(m[5], 10);
  if (mo < 1 || mo > 12) return '';
  const day = lang === 'zh' ? `${mo}月${d}日` : `${d} ${X.months[mo - 1]}`;
  return t('vs.last', lang, { hits: m[1], total: m[2], day });
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}
