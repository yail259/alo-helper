// The one door between the Svelte windows and the Rust core (desktop/spec/contract.md).
// Outside Tauri (a plain browser, the /gallery page) it runs in MOCK mode: commands are logged and
// state comes from fixtures.ts, picked with URL parameters: ?fx=<fixture>&lang=en|zh&fs=<size>.
import { tick } from 'svelte';
import { fixture } from './fixtures';
import type { Lang } from './words';

type Args = Record<string, unknown>;

export const inTauri: boolean =
  typeof window !== 'undefined' && (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ !== undefined;

export const mockLog: { cmd: string; args?: Args }[] = [];

/** invoke(name, args); in mock mode logs it and returns null. */
export async function call(cmd: string, args?: Args): Promise<unknown> {
  if (inTauri) {
    const { invoke } = await import('@tauri-apps/api/core');
    try {
      return await invoke(cmd, args);
    } catch (e) {
      console.error('invoke failed', cmd, e);
      return null;
    }
  }
  mockLog.push({ cmd, args });
  console.log('[alo mock] invoke', cmd, args ?? '');
  window.parent?.postMessage({ alo: 'invoke', label: currentLabel, cmd, args }, '*');
  return null;
}

let currentLabel = '';

export interface Params { fx: string; lang: Lang; fs: number }

export function params(): Params {
  const q = new URLSearchParams(typeof location !== 'undefined' ? location.search : '');
  return {
    fx: q.get('fx') || '',
    lang: q.get('lang') === 'zh' ? 'zh' : 'en',
    fs: parseInt(q.get('fs') || '22', 10) || 22,
  };
}

const FONT_CHECKS = ['400 20px "Atkinson Hyperlegible"', '700 20px "Atkinson Hyperlegible"', '400 20px "Young Serif"'];

/** Wait for the shipped fonts (and Chinese serif when needed) so the first paint is final. */
export async function fontsReady(lang: Lang): Promise<void> {
  if (typeof document === 'undefined' || !document.fonts) return;
  const loads = FONT_CHECKS.map((f) => document.fonts.load(f));
  if (lang === 'zh') loads.push(document.fonts.load('400 20px "Noto Serif SC"', '阿洛'));
  try {
    await Promise.race([Promise.all(loads), new Promise((r) => setTimeout(r, 1500))]);
  } catch {
    /* render anyway */
  }
}

function reveal() {
  document.documentElement.classList.remove('booting');
}

/**
 * Subscribe a window to its state. Listens to `state:<label>` (and `level:<label>` when onLevel is
 * given) BEFORE calling ui_ready, so the core's first snapshot is never missed. The page stays
 * invisible until the first state is rendered with its fonts loaded.
 */
export async function connect<T extends object>(
  label: string,
  onState: (s: T) => void,
  onLevel?: (rms: number) => void,
): Promise<() => void> {
  currentLabel = label;
  document.documentElement.dataset.window = label;
  document.addEventListener('contextmenu', (e) => {
    const el = e.target as HTMLElement | null;
    if (!el?.closest('input, textarea')) e.preventDefault();
  });
  let first = true;
  const apply = async (s: T) => {
    onState(s);
    if (first) {
      first = false;
      const lang = (s as { lang?: Lang }).lang ?? 'en';
      await fontsReady(lang);
      await tick();
      reveal();
    }
  };

  if (inTauri) {
    const { listen } = await import('@tauri-apps/api/event');
    const offs = [await listen<T>(`state:${label}`, (e) => void apply(e.payload))];
    if (onLevel) offs.push(await listen<{ rms: number }>(`level:${label}`, (e) => onLevel(e.payload.rms)));
    await call('ui_ready', { label });
    return () => offs.forEach((f) => f());
  }

  // MOCK
  const p = params();
  const s = fixture(label, p.fx, p.lang, p.fs) as T;
  await apply(s);
  const onMsg = (e: MessageEvent) => {
    if (e.data?.alo === 'state' && e.data.label === label) void apply(e.data.state as T);
  };
  window.addEventListener('message', onMsg);
  let timer: ReturnType<typeof setInterval> | undefined;
  if (onLevel) {
    const t0 = performance.now();
    timer = setInterval(() => {
      const t = (performance.now() - t0) / 1000;
      // a voice-like envelope: syllables over a slow phrase swell, with quiet gaps
      const syll = Math.max(0, Math.sin(t * 9.0) * 0.6 + Math.sin(t * 3.7) * 0.5);
      const phrase = Math.max(0, Math.sin(t * 0.9) + 0.35);
      onLevel(0.0005 + 0.06 * syll * phrase * (0.75 + 0.25 * Math.random()));
    }, 33);
  }
  return () => {
    window.removeEventListener('message', onMsg);
    if (timer) clearInterval(timer);
  };
}

/** Tell the core which parts of a click-through window take clicks (CSS px, window-relative). */
export function hitRects(label: string, rects: { x: number; y: number; w: number; h: number }[]) {
  void call('hit_rects', { label, rects: rects.map((r) => ({ x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) })) });
}

/**
 * Drag the native window (Tauri startDragging; capability core:window:allow-start-dragging). The core
 * notices the move itself; when the window has stopped moving we send face_moved{} / panel_moved{}.
 */
export async function dragWindow(kind: 'face' | 'panel'): Promise<void> {
  if (!inTauri) return;
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  const w = getCurrentWindow();
  let moved = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const finish = () => {
    off();
    if (moved) void call(kind === 'face' ? 'face_moved' : 'panel_moved', {});
  };
  const off = await w.onMoved(() => {
    moved = true;
    clearTimeout(timer);
    timer = setTimeout(finish, 350);
  });
  timer = setTimeout(finish, 8000); // never moved: stop listening
  await w.startDragging();
}
/** Listen to an extra core event (e.g. settings:page). No-op in mock mode. */
export async function on<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { listen } = await import('@tauri-apps/api/event');
  return listen<T>(event, (e) => cb(e.payload));
}
