// Mock states for every window, used outside Tauri (plain browser, /gallery).
import { t, type Lang } from './words';
import type {
  CoverState, FaceState, PanelState, PillState, PointersState, SettingsState, SetupState, TourState, WaitingState,
} from './types';

const HELPER = { en: 'Sam', zh: '小明' };

const ANSWER = {
  en: 'Hold the Ctrl key and roll the mouse wheel up. The writing grows as you roll. Roll it down to make the writing smaller again.\nIf you only want this page bigger, that is all you need to do.',
  zh: '按住 Ctrl 键，然后把鼠标滚轮往上滚。字会跟着变大。往下滚，字就会变小。\n如果只想把这一页变大，这样就可以了。',
};
const QUESTION = { en: 'How do I make the writing bigger?', zh: '怎么把字变大？' };
const LONG = {
  en: 'Here is how to send the photo to Sam. First, open your email by clicking the envelope at the bottom of the screen. Then click "New message" at the top left. Type Sam\'s name in the "To" box; it will show his address as you type, so click it. Then click the paper clip, find the photo in your Pictures folder, and double-click it. Finally, click the blue Send button. I can do any of these steps for you if you like. Just ask me.',
  zh: '下面告诉您怎么把照片发给小明。首先，点屏幕下面的信封图标，打开邮件。然后点左上角的“新邮件”。在“收件人”一栏里输入小明的名字，打字的时候会出现他的地址，点一下就行。接着点回形针，在“图片”文件夹里找到那张照片，双击它。最后，点蓝色的“发送”按钮。这些步骤我都可以帮您做，您说一声就行。',
};

export const faceFixtures = ['idle', 'listening', 'listening-loud', 'holding', 'thinking', 'talking', 'missed', 'acting'] as const;

export function faceFixture(name: string, lang: Lang, fs: number): FaceState {
  const base: FaceState = { state: 'idle', mode: 'idle', level: 0, hideShown: true, lang, fontSize: fs, holding: false, acting: false };
  switch (name) {
    case 'listening': return { ...base, state: 'listening', mode: 'done', level: 0.35, hideShown: false };
    case 'listening-loud': return { ...base, state: 'listening', mode: 'done', level: 1, hideShown: false };
    case 'holding': return { ...base, state: 'listening', mode: 'idle', level: 0.6, hideShown: false, holding: true };
    case 'thinking': return { ...base, state: 'thinking', mode: 'busy', hideShown: false };
    case 'talking': return { ...base, state: 'talking', mode: 'speaking', hideShown: false };
    case 'missed': return { ...base, state: 'missed', mode: 'idle', hideShown: false };
    case 'acting': return { ...base, state: 'thinking', mode: 'busy', hideShown: false, acting: true };
  }
  return base;
}

export const panelFixtures = [
  'listening', 'partial', 'asked', 'streaming', 'answer', 'answer-highlight', 'long', 'typing', 'didnt-catch',
  'mic-muted', 'doing', 'sent', 'message', 'confirm', 'help', 'unattended', 'warning',
] as const;

export function panelFixture(name: string, lang: Lang, fs: number): PanelState {
  const helper = HELPER[lang];
  const base: PanelState = {
    visible: true, status: '', heard: '', text: '', highlight: '', typing: false, helper, canRepeat: false, lang, fontSize: fs,
  };
  const q = QUESTION[lang];
  switch (name) {
    case 'listening': return { ...base, text: t('listening_now', lang) };
    case 'partial': return { ...base, text: t('listening_now', lang), heard: lang === 'zh' ? '怎么把字' : 'How do I make the' };
    case 'asked': return { ...base, status: t('looking', lang), heard: q, text: t('looking_say', lang) };
    case 'streaming': return { ...base, heard: q, text: ANSWER[lang].slice(0, lang === 'zh' ? 30 : 70) };
    case 'answer': return { ...base, heard: q, text: ANSWER[lang], canRepeat: true };
    case 'answer-highlight': return { ...base, heard: q, text: ANSWER[lang], canRepeat: true,
      highlight: lang === 'zh' ? '字会跟着变大。' : 'The writing grows as you roll.' };
    case 'long': return { ...base, heard: lang === 'zh' ? '怎么把照片发给小明' : 'How do I send the photo to Sam', text: LONG[lang], canRepeat: true,
      highlight: lang === 'zh' ? '最后，点蓝色的“发送”按钮。' : 'Finally, click the blue Send button.' };
    case 'typing': return { ...base, heard: q, text: ANSWER[lang], canRepeat: true, typing: true };
    case 'didnt-catch': return { ...base, status: t('didnt_catch', lang), typing: true };
    case 'mic-muted': return { ...base, status: t('mic_muted', lang), typing: true };
    case 'doing': return { ...base, status: t('doing', lang, { what: lang === 'zh' ? '点“发送”按钮' : 'clicking the Send button' }), heard: q, text: t('looking_say', lang) };
    case 'sent': return { ...base, text: t('sent_helper', lang, { helper }) };
    case 'message': return { ...base, text: t('msg_from', lang, { who: helper, text: lang === 'zh' ? '妈，我晚上七点给您打电话。' : 'Hi Mum, I will call you at seven tonight.' }), canRepeat: true };
    case 'confirm': return { ...base, heard: q, text: t('looking_say', lang),
      confirm: { description: lang === 'zh' ? '点“发送”按钮，把邮件发给小明' : 'Click the Send button to send the email to Sam', allowVoice: true } };
    case 'help':
    case 'unattended': {
      const v = { who: helper }, k = name === 'help' ? 'help' : 'unattended';
      return { ...base, text: '', confirm: { title: t(k + '_title', lang, v), description: t(k + '_ask', lang, v), yes: t(k + '_yes', lang), allowVoice: false } };
    }
    case 'warning': return { ...base, heard: q, text: '',
      warning: { title: t('scam_title', lang), text: (lang === 'zh' ? '这个网页说您的电脑中了病毒，要您打电话。真正的公司不会这样做。' : 'This page says your computer has a virus and asks you to call a number. Real companies never do this.') + '\n\n' + t('scam_rules', lang, { helper }) } };
  }
  return { ...base, text: t('greet_panel', lang) };
}

export const pillFixtures = ['listen', 'hold', 'think', 'help'] as const;
export function pillFixture(name: string, lang: Lang, fs: number): PillState {
  return { state: (pillFixtures as readonly string[]).includes(name) ? (name as PillState['state']) : 'listen', lang, fontSize: fs };
}

export const coverFixtures = ['cover'] as const;
export function coverFixture(_n: string, lang: Lang, fs: number): CoverState {
  return { visible: true, lang, fontSize: fs, helper: HELPER[lang] };
}

export const pointerFixtures = ['two'] as const;
export function pointerFixture(_n: string, lang: Lang, fs: number): PointersState {
  return { fontSize: fs, points: [
    { x: 380, y: 260, label: lang === 'zh' ? '点这里' : 'Click here' },
    { x: 1000, y: 640, label: lang === 'zh' ? '发送' : 'Send' },
  ] };
}

export const tourFixtures = ['0', '1', '2', '3'] as const;
export function tourFixture(n: string, lang: Lang, fs: number): TourState {
  return { lang, fontSize: fs, step: Math.max(0, Math.min(3, parseInt(n || '0', 10) || 0)) };
}

export const waitingFixtures = ['getting-ready', 'code', 'no-internet'] as const;
export function waitingFixture(n: string, lang: Lang, fs: number): WaitingState {
  if (n === 'code') return { code: '482913', url: 'https://alo.example/add', lang, fontSize: fs };
  if (n === 'no-internet') return { code: '', url: '', lang, fontSize: fs, error: true };
  return { code: '', url: '', lang, fontSize: fs };
}

export const settingsFixtures = [
  'hearing', 'hearing-test', 'speaking', 'looks', 'family', 'about', 'about-running', 'about-results',
  'vs-ready', 'vs-room', 'vs-countdown', 'vs-listen', 'vs-hit', 'vs-miss', 'vs-result-ok', 'vs-result-some', 'vs-result-no',
  'vs-no-mic', 'vs-try', 'vs-try-yes', 'vs-try-no',
] as const;

export const defaultConfig: Record<string, unknown> = {
  person_name: 'Mum', helper_name: 'Sam', language: 'en', font_size: 22, help_key: 'rctrl', voice_input: true,
  wake_word: true, chimes: true, alo_volume: 1.0, speech_speed: 0.9, end_pause: 0.8, interrupt: true,
  auto_volume: true, sentence_gap: 0.25, quiet_hours: 'off', night_quieter: true, tts_voice: 'af_heart',
  tts_voice_zh: 'zf_xiaoxiao', mic_device: 'auto', speaker_device: 'auto', speech_ratio: 2.5, wake_aliases: [],
  voice_setup_last: '3/3 2026-12-13', ask_before_acting: true, voice_yes_for_low_risk: false, scan_enabled: true,
  scam_cover: true, share_questions: true,
};

/** A voice-setup screen the way the voice area would send it (audio.md §6.4). */
export function setupScreen(n: string, lang: Lang): SetupState {
  const v = (k: string, x?: Record<string, string | number>) => t('vs.' + k, lang, x);
  const zh = lang === 'zh';
  const heardOk = (q: string) => ({ ok: true, text: v('heard_q', { q }) });
  const miss = { ok: false, text: v('nothing') };
  const h1 = heardOk(zh ? '嘿，阿洛' : 'Hey Alo');
  const h3 = heardOk(zh ? '嘿阿洛' : 'Hey, Alo.');
  const base: SetupState = { title: v('hello'), line: v('intro'), rings: ['wait', 'wait', 'wait'], heard: [], face: 'idle', buttons: 'ready', quiet: null, meter: null, nod: 0 };
  const phrase = v('phrase');
  const busy = { buttons: 'busy' as const, phrase, line: '', meter: 0.55 };
  switch (n) {
    case 'vs-room': return { ...base, title: v('quiet'), line: v('quiet_show'), rings: [], face: 'listening', buttons: 'busy', quiet: 0.45 };
    case 'vs-countdown': return { ...base, ...busy, title: v('get_ready', { n: 2 }), rings: ['hit', 'wait', 'wait'], heard: [h1], face: 'listening', meter: 0.05 };
    case 'vs-listen': return { ...base, ...busy, title: v('say_now'), rings: ['hit', 'listen', 'wait'], heard: [h1], face: 'listening' };
    case 'vs-hit': return { ...base, ...busy, title: v('t_hit'), rings: ['hit', 'hit', 'wait'], heard: [h1, h3], face: 'idle', nod: 1, meter: 0.1 };
    case 'vs-miss': return { ...base, ...busy, title: v('t_miss'), rings: ['hit', 'miss', 'wait'], heard: [h1, miss], face: 'worried', meter: 0.02 };
    case 'vs-result-ok': return { ...base, title: v('t_ok'), line: v('all'), rings: ['hit', 'hit', 'hit'], heard: [h1, h3, h1], face: 'idle', buttons: 'done_ok', nod: 1 };
    case 'vs-result-some': return { ...base, title: v('t_ok'), line: v('some', { n: 2, total: 3 }), rings: ['hit', 'miss', 'hit'], heard: [h1, miss, h3], tips: v('tip_closer'), face: 'idle', buttons: 'done_ok', nod: 1 };
    case 'vs-result-no': return { ...base, title: v('t_no'), line: v('none'), rings: ['miss', 'miss', 'miss'], heard: [miss, { ok: false, text: v('heard_q', { q: zh ? '你好' : 'hello' }) }, miss], tips: v('tip_noisy'), face: 'worried', buttons: 'done' };
    case 'vs-no-mic': return { ...base, title: v('t_no'), line: v('no_mic'), rings: [], tips: v('tip_mic'), face: 'worried', buttons: 'done' };
    case 'vs-try': return { ...base, title: v('say_now'), line: '', phrase, rings: [], face: 'listening', buttons: 'busy', meter: 0.4 };
    case 'vs-try-yes': return { ...base, title: v('try_yes'), line: '', rings: [], face: 'idle', buttons: 'done_ok', nod: 1 };
    case 'vs-try-no': return { ...base, title: v('try_no'), line: '', rings: [], tips: v('tip_closer'), face: 'worried', buttons: 'done_ok' };
  }
  return base;
}

export function settingsFixture(n: string, lang: Lang, fs: number): SettingsState {
  const s: SettingsState = {
    config: { ...defaultConfig, language: lang, font_size: fs, quiet_hours: n === 'hearing' ? '22:00-07:00' : 'off' },
    devices: { mics: ['Microphone Array (Realtek(R) Audio)', 'Headset Microphone (Jabra EVOLVE 20)', 'ZOOM H6studio'], speakers: ['Speakers (Realtek(R) Audio)', 'Headphones (Jabra EVOLVE 20)'], using_mic: 'Microphone Array (Realtek(R) Audio)' },
    version: '0.2.0', lastSetup: '3/3 2026-12-13', paired: true, lang, fontSize: fs, helper: HELPER[lang], page: 0, pageReq: 1, mic: 'ok',
  };
  const zh = lang === 'zh';
  switch (n) {
    case 'hearing-test': return { ...s, hearTest: { phase: 'heard', text: zh ? '今天天气怎么样' : "what's the weather like today" } };
    case 'speaking': return { ...s, page: 1 };
    case 'looks': return { ...s, page: 2 };
    case 'family': return { ...s, page: 3 };
    case 'about': return { ...s, page: 4 };
    case 'about-running': return { ...s, page: 4, selftestRunning: true, selftest: [
      { name: 'mic', ok: true, detail: t('st.mic_ok', lang, { d: 'Microphone Array (Realtek(R) Audio)' }) },
      { name: 'hearing', ok: true, detail: t('st.quiet_room', lang) },
    ] };
    case 'about-results': return { ...s, page: 4, selftest: [
      { name: 'mic', ok: true, detail: t('st.mic_ok', lang, { d: 'Microphone Array (Realtek(R) Audio)' }) },
      { name: 'hearing', ok: false, detail: t('st.noisy_room', lang) },
      { name: 'speaker', ok: true, detail: t('st.spk_ok', lang, { n: 2 }) },
      { name: 'sound', ok: true, detail: t('st.sound_ok', lang, { v: 64 }) },
      { name: 'internet', ok: true, detail: t('st.net_ok', lang) },
      { name: 'server', ok: false, detail: t('st.srv_down', lang) },
      { name: 'voice', ok: true, detail: t('st.voice_ok', lang) },
      { name: 'version', ok: true, detail: '0.2.0' },
    ] };
  }
  if (n.startsWith('vs-')) return { ...s, setup: setupScreen(n, lang) };
  return s;
}

export const menuFixtures = ['face', 'tray', 'tray-paused'] as const;

function menuFixture(name: string, lang: Lang, fs: number) {
  return { lang, fontSize: fs, kind: name.startsWith('tray') ? 'tray' : 'face', paused: name === 'tray-paused' };
}

export function fixture(label: string, name: string, lang: Lang, fs: number): object {
  switch (label) {
    case 'face': return faceFixture(name, lang, fs);
    case 'panel': return panelFixture(name || 'answer', lang, fs);
    case 'pill': return pillFixture(name, lang, fs);
    case 'cover': return coverFixture(name, lang, fs);
    case 'pointers': return pointerFixture(name, lang, fs);
    case 'tour': return tourFixture(name, lang, fs);
    case 'waiting': return waitingFixture(name, lang, fs);
    case 'settings': return settingsFixture(name || 'hearing', lang, fs);
    case 'menu': return menuFixture(name || 'face', lang, fs);
  }
  return {};
}

export const allFixtures: Record<string, readonly string[]> = {
  face: faceFixtures, panel: panelFixtures, pill: pillFixtures, cover: coverFixtures, pointers: pointerFixtures,
  tour: tourFixtures, waiting: waitingFixtures, settings: settingsFixtures, menu: menuFixtures,
};
