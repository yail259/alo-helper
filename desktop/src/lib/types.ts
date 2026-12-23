import type { Lang } from './words';
export type { Lang };

export type Face = 'idle' | 'listening' | 'talking' | 'worried';

export interface FaceState {
  state: 'idle' | 'listening' | 'thinking' | 'talking' | 'missed';
  mode: 'idle' | 'done' | 'speaking' | 'busy';
  level: number; // 0..1, already normalised (dB mapping, ui.md §21 #3)
  hideShown: boolean;
  lang: Lang;
  fontSize: number;
  holding: boolean;
  acting: boolean;
  /** optional (NOTES ## ui): false = fade out; the core hides the native window 200 ms later. */
  visible?: boolean;
  /** optional: listening for "Hey Alo" (ui.md §21 #15). */
}

export interface PanelState {
  visible: boolean;
  status: string;
  heard: string;
  text: string;
  highlight: string;
  typing: boolean;
  helper: string;
  canRepeat: boolean;
  lang: Lang;
  fontSize: number;
  confirm?: { description: string; allowVoice: boolean; title?: string | null; yes?: string | null } | null;
  warning?: { title: string; text: string } | null;
}

export interface PillState {
  state: 'off' | 'listen' | 'hold' | 'think' | 'help';
  lang: Lang;
  fontSize: number;
}

export interface Rect { x: number; y: number; w: number; h: number }

export interface CoverState {
  visible: boolean;
  lang: Lang;
  fontSize: number;
  helper: string;
  /** optional: the primary screen's rect inside the cover window, CSS px. Default: the whole window. */
  primary?: Rect;
}

export interface PointersState {
  points: { x: number; y: number; label?: string }[];
  fontSize?: number;
}

export interface WaitingState {
  code: string;
  url: string;
  lang: Lang;
  fontSize: number;
  /** optional: true after a network error (shows no_internet_yet). */
  error?: boolean;
}

export interface TourState {
  lang: Lang;
  fontSize: number;
  /** optional: start on this step (0..3). */
  step?: number;
}

export type Ring = 'wait' | 'listen' | 'hit' | 'miss';

/** `state:setup`: one voice-setup screen, strings already in the right language (voice area). */
export interface SetupState {
  title: string;
  eyebrow?: string;
  line?: string;
  phrase?: string;
  alt?: string;
  rings: Ring[];
  heard: { ok: boolean; text: string }[];
  tips?: string;
  face: Face;
  buttons: 'ready' | 'busy' | 'done' | 'done_ok';
  /** 0..1 room-listening progress, or null when not shown */
  quiet: number | null;
  /** 0..1 live voice level, or null when not shown */
  meter: number | null;
  /** optional: bump to play the nod (success) */
  nod?: number;
}

export interface SelfTestRow { name: string; key?: string; ok: boolean; detail: string } // key: stable id ("mic"); name: localised

export interface SettingsState {
  config: Record<string, unknown>;
  devices: { mics: string[]; speakers: string[]; using_mic: string };
  version: string;
  selftest?: SelfTestRow[] | null;
  setup?: SetupState | null;
  lastSetup: string;
  paired: boolean;
  // additions (NOTES ## ui)
  lang: Lang;
  fontSize: number;
  helper: string;
  /** go to this page (0..4) when it changes */
  page?: number;
  pageReq?: number;
  openSetup?: boolean;
  selftestRunning?: boolean;
  mic?: 'ok' | 'silent' | 'no_microphone' | 'starting';
  /** the "Test" chip under the microphone level */
  hearTest?: { phase: 'listening' | 'partial' | 'heard' | 'nothing'; text: string } | null;
  checkingUpdates?: boolean;
}
