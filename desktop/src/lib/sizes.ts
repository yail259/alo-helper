// Fixed window sizes, in CSS px (= logical px; multiply by the scale factor for physical).
// The core (windows.rs) uses the same formulas; the windows lay themselves out to fill whatever size
// they get, so these only need to be big enough for the tallest state. See desktop/spec/NOTES.md "## ui".
import { clamp } from './words';

export const MARGIN = { left: 26, right: 26, top: 16, bottom: 36 }; // shadow room around a card

/** Alo's face beside a card title: 64 px (BRAND FACE), growing a little with big text. */
export function cardFace(fs: number): number {
  return Math.max(64, Math.round(fs * 2.4));
}

export function faceGeom(fs: number) {
  const facePx = Math.max(104, fs * 5);
  const labelFs = fs + 2;
  const pillH = Math.round(labelFs * 2.1);
  const pillW = Math.ceil(labelFs * 4.6) + pillH; // widest label (both languages) + pill_h
  const top = 16; // room for the listening ring above the face
  const pillTop = top + Math.floor(facePx * 0.86);
  const w = Math.max(facePx + 32, pillW + 12);
  const h = pillTop + pillH + 10;
  return { facePx, labelFs, pillH, pillW, top, pillTop, w, h };
}

export function panelGeom(fs: number) {
  const textW = clamp(Math.round(fs * 21), 440, 780);
  const cardW = textW + 56;
  const cardH = clamp(Math.round(fs * 17) + 64, 380, 760);
  return { textW, cardW, cardH, w: cardW + MARGIN.left + MARGIN.right, h: cardH + MARGIN.top + MARGIN.bottom };
}

export function pillGeom(fs0: number) {
  const fs = clamp(fs0, 18, 30);
  const h = fs * 3;
  // measured: the widest state (English "Listening · let go when done") is 562 px at 18, 795 at 30
  return { fs, h, w: Math.round(fs * 19.5) + 270, hWin: h + 40 };
}

export function tourGeom(fs0: number) {
  const fs = clamp(fs0, 18, 30);
  const textW = Math.max(480, Math.round(fs * 20));
  const cardW = textW + 80;
  const cardH = Math.round(fs * 11) + 140;
  return { fs, textW, cardW, cardH, w: cardW + MARGIN.left + MARGIN.right, h: cardH + MARGIN.top + MARGIN.bottom };
}

export function settingsGeom(fs0: number) {
  const fs = clamp(fs0, 17, 28);
  return { fs, w: Math.max(1000, fs * 40), h: Math.max(760, fs * 30) };
}

export function voiceGeom(fs0: number) {
  const fs = clamp(fs0, 18, 28);
  const textW = Math.max(480, Math.round(fs * 20));
  return { fs, textW, cardW: textW + 80 };
}

export function waitingGeom(fs: number) {
  return { w: Math.max(560, Math.round(fs * 18)), h: Math.round(fs * 9.5) + 220 }; // inner size of a framed window
}

/** Window sizes for every label, for the gallery and the NOTES table. */
export function windowSize(label: string, fs: number): { w: number; h: number } {
  switch (label) {
    case 'face': { const g = faceGeom(fs); return { w: g.w, h: g.h }; }
    case 'panel': { const g = panelGeom(fs); return { w: g.w, h: g.h }; }
    case 'pill': { const g = pillGeom(fs); return { w: g.w, h: g.hWin }; }
    case 'tour': { const g = tourGeom(fs); return { w: g.w, h: g.h }; }
    case 'settings': return settingsGeom(fs);
    case 'waiting': return waitingGeom(fs);
    case 'cover': return { w: 1280, h: 720 };
    case 'pointers': return { w: 1280, h: 720 };
  }
  return { w: 800, h: 600 };
}
