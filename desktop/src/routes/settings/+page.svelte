<script lang="ts">
  // Settings (ui.md §15). Changes apply at once (set_settings); there is no Save. Language and text
  // size reflow in place: nothing is torn down, every page keeps its scroll (§21 #7). Rows have
  // fixed shapes (quiet hours' times are always there, dimmed when off; self-test rows are
  // pre-drawn), so nothing grows under the mouse.
  import { onMount, untrack } from 'svelte';
  import AloFace from '$lib/components/AloFace.svelte';
  import Button from '$lib/components/Button.svelte';
  import LevelLine from '$lib/components/LevelLine.svelte';
  import Select from '$lib/components/Select.svelte';
  import Slider from '$lib/components/Slider.svelte';
  import Switch from '$lib/components/Switch.svelte';
  import VoiceSetup from '$lib/components/VoiceSetup.svelte';
  import { call, connect, on } from '$lib/bridge';
  import { settingsFixture, setupScreen } from '$lib/fixtures';
  import { settingsGeom, voiceGeom } from '$lib/sizes';
  import { clamp, helpKeys, languages, lastSetupText, setting, t, type Lang } from '$lib/words';
  import type { SettingsState, SetupState } from '$lib/types';

  let s: SettingsState = $state(settingsFixture('hearing', 'en', 22));
  let cfg: Record<string, unknown> = $state(untrack(() => ({ ...s.config })));
  let page = $state(0);
  let dragging = false;

  // language and text size: follow the snapshot, but react at once to her own change
  let langOverride: Lang | null = $state(null);
  const lang: Lang = $derived(langOverride ?? s.lang);
  let fsLocal: number | null = $state(null);
  const fs = $derived(clamp(fsLocal ?? s.fontSize, 17, 28));
  const small = $derived(fs - 2); // in-card buttons, one step smaller
  const L = (k: string, v?: Record<string, string | number>) => t('set.' + k, lang, v);

  function apply(n: SettingsState) {
    s = n;
    if (!dragging) cfg = { ...n.config };
    langOverride = null;
    fsLocal = null;
    if (typeof n.pageReq === 'number' && n.pageReq !== lastReq) {
      lastReq = n.pageReq;
      if (typeof n.page === 'number') page = n.page;
      if (n.openSetup) sheet = true;
    }
    if (n.setup) { setup = n.setup; sheet = true; }
    if (n.selftest) running = !!n.selftestRunning;
  }
  let lastReq = 0;

  function set(key: string, value: unknown) {
    cfg[key] = value;
    void call('set_settings', { values: { [key]: value } });
  }
  function setMany(values: Record<string, unknown>) {
    Object.assign(cfg, values);
    void call('set_settings', { values });
  }
  const action = (name: string, args?: Record<string, unknown>) => call('settings_action', args ? { name, args } : { name });

  const b = (k: string) => cfg[k] === true;
  const n = (k: string, d: number) => (typeof cfg[k] === 'number' ? (cfg[k] as number) : d);
  const str = (k: string, d: string) => (typeof cfg[k] === 'string' ? (cfg[k] as string) : d);

  // ---- pages ----
  const pages = ['hearing', 'speaking', 'looks', 'family', 'about'] as const;
  const RESET: Record<number, Record<string, unknown>> = {
    0: { mic_device: 'auto', wake_word: true, end_pause: 0.8, help_key: 'rctrl', interrupt: true, quiet_hours: 'off' },
    1: { speaker_device: 'auto', speech_speed: 0.9, alo_volume: 1.0, sentence_gap: 0.25, chimes: true, auto_volume: true, night_quieter: true },
    2: { font_size: 22 },
  };
  const scrollers: HTMLElement[] = $state([]);

  // ---- hearing ----
  const micOptions = $derived([{ value: 'auto', label: L('auto_mic') }, ...s.devices.mics.map((m) => ({ value: m, label: m }))]);
  const micState = $derived(s.mic ?? 'starting');
  const micDot = $derived(micState === 'ok' ? 'var(--sage)' : micState === 'silent' ? 'var(--amber)' : micState === 'no_microphone' ? 'var(--care)' : 'var(--ink2)');
  let rms = $state(0);
  const hearChip = $derived.by(() => {
    const h = s.hearTest;
    if (!h) return '';
    if (h.phase === 'listening') return L('listening');
    if (h.phase === 'partial') return '… ' + h.text;
    if (h.phase === 'heard') return L('heard', { q: h.text });
    return L('heard_nothing');
  });
  const helpOptions = $derived(helpKeys.map((k) => ({ value: k.value, label: lang === 'zh' ? k.zh : k.en })));
  const times = Array.from({ length: 48 }, (_, i) => `${String(Math.floor(i / 2)).padStart(2, '0')}:${i % 2 ? '30' : '00'}`);
  const timeOptions = times.map((x) => ({ value: x, label: x }));
  const quiet = $derived(str('quiet_hours', 'off'));
  const quietOn = $derived(/^\d\d:\d\d-\d\d:\d\d$/.test(quiet));
  const qFrom = $derived(quietOn ? quiet.slice(0, 5) : '22:00');
  const qTo = $derived(quietOn ? quiet.slice(6, 11) : '07:00');
  const lastSetup = $derived(lastSetupText(s.lastSetup || str('voice_setup_last', ''), lang));

  // ---- speaking ----
  const spkOptions = $derived([{ value: 'auto', label: L('auto_speaker') }, ...s.devices.speakers.map((m) => ({ value: m, label: m }))]);
  const pct = (v: number) => `${Math.round(v * 100)}%`;
  const secs = (v: number, d = 1) => L('seconds', { n: v.toFixed(d) });

  // ---- looks ----
  const langOptions = $derived(languages.map((l) => ({ value: l.value, label: lang === 'zh' ? l.zh : l.en })));
  let fsTimer: ReturnType<typeof setTimeout> | undefined;
  function pickLanguage(v: string) {
    set('language', v);
    const eff = setting(v);
    if (eff !== 'auto') langOverride = eff;
  }
  function textSize(v: number, released: boolean) {
    cfg.font_size = v;
    if (!released) { dragging = true; return; }
    dragging = false;
    set('font_size', v);
    clearTimeout(fsTimer);
    fsTimer = setTimeout(() => (fsLocal = v), 450);
  }
  const spots = [
    { w: 'top-left', g: '↖', a: 'start start' }, { w: 'top', g: '↑', a: 'start center' }, { w: 'top-right', g: '↗', a: 'start end' },
    { w: 'left', g: '←', a: 'center start' }, { w: '', g: '', a: '' }, { w: 'right', g: '→', a: 'center end' },
    { w: 'bottom-left', g: '↙', a: 'end start' }, { w: 'bottom', g: '↓', a: 'end center' }, { w: 'bottom-right', g: '↘', a: 'end end' },
  ];

  // ---- about ----
  let checking = $state(false);
  let copied = $state(false);
  let running = $state(false);
  const CHECKS = ['mic', 'hearing', 'speaker', 'sound', 'internet', 'server', 'voice', 'version'];
  const results = $derived(CHECKS.map((name) => ({ name, r: (s.selftest ?? []).find((x) => (x.key ?? x.name) === name) })));
  const extra = $derived((s.selftest ?? []).filter((x) => !CHECKS.includes(x.key ?? x.name)));
  const isRunning = $derived(running || !!s.selftestRunning);
  const checkName = (k: string) => (t('st.' + k, lang) === 'st.' + k ? k : t('st.' + k, lang));

  // ---- voice setup sheet ----
  let sheet = $state(false);
  let setup: SetupState | null = $state(null);
  const vg = $derived(voiceGeom(s.fontSize));
  const sheetState: SetupState = $derived(setup ?? setupScreen('vs-ready', lang));
  function openSetup() { setup = null; sheet = true; }
  function closeSetup() { void action('voice_setup_stop'); sheet = false; setup = null; }

  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    if (sheet) { e.preventDefault(); closeSetup(); }
  }

  onMount(() => {
    const offs: (() => void)[] = [];
    void connect<SettingsState>('settings', apply, (r) => (rms = r)).then((f) => offs.push(f));
    void on<number>('settings:page', (p) => (page = p)).then((f) => offs.push(f));
    void on<boolean>('settings:voice_setup', (v) => { if (v) { page = 0; sheet = true; } }).then((f) => offs.push(f));
    void on<SetupState>('state:setup', (st) => { setup = st; sheet = true; }).then((f) => offs.push(f));
    return () => offs.forEach((f) => f());
  });

  const sideW = $derived(clamp(Math.round(fs * 12.5), 230, 320));
  const vgH = $derived(Math.round(vg.fs * 21) + 200);
</script>

<svelte:window onkeydown={onKey} />

{#snippet icon(k: string)}
  <svg width={Math.round(fs * 1.05)} height={Math.round(fs * 1.05)} viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {#if k === 'hearing'}<rect x="7" y="2.5" width="6" height="10" rx="3" /><path d="M4.5 10a5.5 5.5 0 0011 0M10 15.5V18" />
    {:else if k === 'speaking'}<path d="M4 8v4h3l4 3V5L7 8H4z" /><path d="M14 7.5a3.5 3.5 0 010 5" />
    {:else if k === 'looks'}<path d="M4 15h12M6 15l4-10 4 10M7.5 11h5" />
    {:else if k === 'family'}<circle cx="7.5" cy="7" r="2.5" /><circle cx="13.5" cy="8" r="2" /><path d="M3 16c0-2.5 2-4 4.5-4s4.5 1.5 4.5 4M12 12.5c2.5-.3 5 1 5 3.5" />
    {:else}<circle cx="10" cy="10" r="7" /><path d="M10 9v5M10 6.5v.1" stroke-width="1.8" />{/if}
  </svg>
{/snippet}

{#snippet switchRow(key: string, labelKey: string, disabled = false)}
  <div class="row sw-row" class:off={disabled} role="presentation" onclick={() => { if (!disabled) set(key, !b(key)); }}>
    <span class="label">{L(labelKey)}</span>
    <Switch checked={b(key)} {disabled} label={L(labelKey)} onchange={(v) => set(key, v)} />
  </div>
{/snippet}

{#snippet sliderRow(key: string, labelKey: string, min: number, max: number, step: number, def: number, show: (v: number) => string, ends: [string, string], preview = false)}
  <div class="row col">
    <div class="line"><span class="label">{L(labelKey)}</span><span class="value">{show(n(key, def))}</span></div>
    <Slider value={n(key, def)} {min} {max} {step} fs={fs} label={L(labelKey)}
      oninput={(v) => { dragging = true; cfg[key] = v; }}
      onrelease={(v) => { dragging = false; set(key, v); if (preview) void action('test_voice'); }} />
    <div class="ends" style:font-size="{fs - 2}px"><span>{L(ends[0])}</span><span>{L(ends[1])}</span></div>
  </div>
{/snippet}

<div class="app" lang={lang} style:--fs="{fs}px" style:font-size="{fs}px">
  <nav class="side" style:width="{sideW}px" aria-label={L('settings')}>
    <div class="brand">
      <AloFace face="idle" size={40} crop="tight" />
      <span style:font-size="{fs + 6}px">{t('alo', lang)}</span>
    </div>
    {#each pages as p, i (p)}
      <button class="nav" class:sel={page === i} style:height="{Math.round(fs * 2.7)}px" onclick={() => (page = i)} aria-current={page === i ? 'page' : undefined}>
        <span class="ico">{@render icon(p)}</span>
        <span class="nl">{L(p)}</span>
      </button>
    {/each}
  </nav>

  <div class="pages">
    {#each pages as p, i (p)}
      <section class="page" class:on={page === i} bind:this={scrollers[i]} aria-hidden={page !== i}>
        <div class="inner">
          <header class="ph">
            <h1 class="t-title" style:font-size="{Math.floor(fs * 2)}px">{L(p)}</h1>
            {#if i in RESET}<button class="reset" style:font-size="{fs - 2}px" onclick={() => setMany(RESET[i])}>{L('reset')}</button>{/if}
          </header>

          {#if p === 'hearing'}
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_mic')}</p>
            <div class="card">
              <div class="row wrap">
                <span class="label nowrap">{L('mic')}</span>
                <Select value={str('mic_device', 'auto')} options={micOptions} fs={small} label={L('mic')} onchange={(v) => set('mic_device', v)} />
              </div>
              <div class="row col">
                <div class="line">
                  <span class="dot" style:background={micDot}></span>
                  <span class="stack state">
                    {#each ['ok', 'silent', 'no_microphone', 'starting'] as k (k)}<span class:on={k === micState} class="value">{L('state_' + k)}</span>{/each}
                  </span>
                  <span class="grow"></span>
                  <Button kind="soft" size={small} title={L('find_mic')} onclick={() => action('find_mic')}>{L('find')}</Button>
                  <Button kind="soft" size={small} title={L('test_hear')} onclick={() => action('test_hear')}>{L('test')}</Button>
                </div>
                <LevelLine rms={rms} height={6} />
                <p class="chip" class:shown={!!hearChip} style:font-size="{fs - 2}px">{hearChip || '\u00a0'}</p>
              </div>
            </div>

            <div class="card gap">
              <div class="row">
                <div class="grow labels">
                  <span class="label">{L('sec_voice')}</span>
                  {#if lastSetup}<span class="note" style:font-size="{fs - 3}px">{lastSetup}</span>{/if}
                </div>
                <Button kind="main" size={small} onclick={openSetup}>{lastSetup ? L('setup_again') : L('setup_voice')}</Button>
              </div>
            </div>

            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_listen')}</p>
            <div class="card">
              {@render switchRow('wake_word', 'wake')}
              {@render sliderRow('end_pause', 'end_pause', 0.5, 2.0, 0.1, 0.8, (v) => secs(v), ['quick', 'patient'])}
              <div class="row wrap">
                <span class="label nowrap">{L('help_key')}</span>
                <Select value={str('help_key', 'rctrl')} options={helpOptions} fs={small} label={L('help_key')} onchange={(v) => set('help_key', v)} />
              </div>
              {@render switchRow('interrupt', 'interrupt')}
              <div class="row col">
                <div class="line sw-row" role="presentation" onclick={() => set('quiet_hours', quietOn ? 'off' : '22:00-07:00')}>
                  <span class="label">{L('quiet_hours')}</span>
                  <Switch checked={quietOn} label={L('quiet_hours')} onchange={(v) => set('quiet_hours', v ? '22:00-07:00' : 'off')} />
                </div>
                <div class="line times" class:dim={!quietOn}>
                  <span>{L('from')}</span>
                  <Select value={qFrom} options={timeOptions} fs={small} disabled={!quietOn} label={L('from')} onchange={(v) => set('quiet_hours', `${v}-${qTo}`)} />
                  <span>{L('to')}</span>
                  <Select value={qTo} options={timeOptions} fs={small} disabled={!quietOn} label={L('to')} onchange={(v) => set('quiet_hours', `${qFrom}-${v}`)} />
                </div>
              </div>
            </div>
          {:else if p === 'speaking'}
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_speaker')}</p>
            <div class="card">
              <div class="row wrap">
                <span class="label nowrap">{L('speaker')}</span>
                <Select value={str('speaker_device', 'auto')} options={spkOptions} fs={small} label={L('speaker')} onchange={(v) => set('speaker_device', v)} />
              </div>
              <div class="row">
                <Button kind="quiet" size={small} onclick={() => action('test_voice')}>{t('test_sound', lang)}</Button>
              </div>
            </div>
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_sound')}</p>
            <div class="card">
              {@render sliderRow('speech_speed', 'speed', 0.6, 1.4, 0.05, 0.9, pct, ['slower', 'faster'], true)}
              {@render sliderRow('alo_volume', 'volume', 0.3, 1.5, 0.05, 1.0, pct, ['quieter', 'louder'], true)}
              {@render sliderRow('sentence_gap', 'gap', 0, 1, 0.05, 0.25, (v) => secs(v, 2), ['short', 'long'])}
            </div>
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_extras')}</p>
            <div class="card">
              {@render switchRow('chimes', 'chimes')}
              {@render switchRow('auto_volume', 'auto_volume')}
              {@render switchRow('night_quieter', 'night')}
            </div>
          {:else if p === 'looks'}
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_text')}</p>
            <div class="card">
              <div class="row wrap">
                <span class="label nowrap">{L('language')}</span>
                <Select value={str('language', 'en')} options={langOptions} fs={small} label={L('language')} onchange={pickLanguage} />
              </div>
              <div class="row col">
                <div class="line"><span class="label">{L('text_size')}</span><span class="value">{n('font_size', 22)}</span></div>
                <Slider value={n('font_size', 22)} min={14} max={40} step={1} fs={fs} label={L('text_size')}
                  oninput={(v) => textSize(v, false)} onrelease={(v) => textSize(v, true)} />
                <div class="ends" style:font-size="{fs - 2}px"><span>{L('smaller')}</span><span>{L('bigger')}</span></div>
              </div>
              <div class="row">
                <Button kind="quiet" size={small} onclick={() => action('restart')}>{L('restart')}</Button>
              </div>
            </div>
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_place')}</p>
            <div class="card">
              <div class="row col">
                <div class="screen" style:height="{Math.round(fs * 11)}px">
                  {#each spots as sp, k (k)}
                    {#if sp.w}
                      <button class="spot" aria-label={sp.w} style:place-self={sp.a} style:width="{Math.round(fs * 2.6)}px" style:height="{Math.round(fs * 2.6)}px" style:font-size="{fs + 4}px"
                        onclick={() => action('move_home', { where: sp.w })}>{sp.g}</button>
                    {:else}<span></span>{/if}
                  {/each}
                </div>
              </div>
            </div>
          {:else if p === 'family'}
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_safety')}</p>
            <div class="card">
              {@render switchRow('ask_before_acting', 'ask_first', true)}
              {@render switchRow('voice_yes_for_low_risk', 'voice_yes', true)}
              {@render switchRow('scan_enabled', 'scan', true)}
              {@render switchRow('scam_cover', 'cover', true)}
              {@render switchRow('share_questions', 'share', true)}
            </div>
            <p class="lock note" style:font-size="{fs - 2}px">
              <svg width={fs - 4} height={fs - 4} viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><rect x="4" y="9" width="12" height="8.5" rx="2" /><path d="M7 9V6.5a3 3 0 016 0V9" /></svg>
              {L('family_note', { helper: s.helper })}
            </p>
          {:else}
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_updates')}</p>
            <div class="card">
              <div class="row">
                <span class="stack grow">
                  <span class="value" class:on={!(checking || s.checkingUpdates)}>{L('version', { v: s.version })}</span>
                  <span class="value" class:on={checking || !!s.checkingUpdates}>{L('checking')}</span>
                </span>
                <Button kind="quiet" size={small} onclick={() => { checking = true; void action('check_updates'); setTimeout(() => (checking = false), 4000); }}>{L('check')}</Button>
              </div>
            </div>
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_check')}</p>
            <div class="card">
              <div class="row">
                <Button kind="main" size={small} disabled={isRunning} onclick={() => { running = true; void action('self_test'); }}>{L('self_test')}</Button>
                <span class="note running" class:shown={isRunning}>{L('testing')}</span>
              </div>
              {#each [...results, ...extra.map((r) => ({ name: r.name, r }))] as row (row.name)}
                <div class="row check" class:pending={!row.r}>
                  <svg class="mark" class:ok={row.r?.ok} class:bad={row.r && !row.r.ok} viewBox="0 0 20 20" width={fs} height={fs} aria-label={row.r ? (row.r.ok ? 'ok' : 'failed') : ''}>
                    {#if !row.r}<circle cx="10" cy="10" r="2" fill="currentColor" />
                    {:else if row.r.ok}<path d="M4.5 10.5l3.6 3.6L15.5 6" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" />
                    {:else}<path d="M5.5 5.5l9 9M14.5 5.5l-9 9" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" />{/if}
                  </svg>
                  <div class="grow labels">
                    <span class="value">{checkName(row.name)}</span>
                    <span class="note" style:font-size="{fs - 3}px">{row.r?.detail || '\u00a0'}</span>
                  </div>
                </div>
              {/each}
            </div>
            <p class="sec t-eyebrow" style:font-size="{fs - 4}px">{L('sec_help')}</p>
            <div class="card">
              <div class="row wrap">
                <Button kind="quiet" size={small} onclick={() => { void action('copy_details'); copied = true; setTimeout(() => (copied = false), 4000); }}>{L('copy')}</Button>
                <span class="note copied" class:shown={copied}>{L('copied')}</span>
              </div>
              <div class="row">
                <Button kind="quiet" size={small} onclick={() => action('tour')}>{t('tray.tour', lang)}</Button>
              </div>
            </div>
          {/if}
        </div>
      </section>
    {/each}
  </div>

  <div class="scrim" class:on={sheet} aria-hidden={!sheet}>
    {#if sheet}
      <VoiceSetup s={sheetState} {lang} fs={vg.fs} textW={vg.textW} cardH={vgH}
        onstart={() => action('voice_setup_start')} ontry={() => action('voice_setup_try')}
        onstop={() => action('voice_setup_stop')} onclose={closeSetup} />
    {/if}
  </div>
</div>

<style>
  .app { position: fixed; inset: 0; display: flex; background: var(--cream); color: var(--ink); line-height: 1.35; }
  .side {
    flex: none; background: var(--paper); border-right: 1px solid var(--line); padding: 24px 16px 20px;
    display: flex; flex-direction: column; gap: 4px;
  }
  .brand { display: flex; align-items: center; gap: 12px; padding: 0 8px 18px; }
  .brand span { font-family: var(--display); }
  .nav {
    display: flex; align-items: center; gap: 12px; width: 100%; border: none; background: transparent; border-radius: 10px;
    padding: 0 14px; color: var(--ink2); font-size: inherit; cursor: pointer; text-align: left;
    transition: background-color 120ms, color 120ms;
  }
  .nav:hover:not(.sel) { background: var(--paper2); }
  .nav.sel { background: var(--white); color: var(--ink); font-weight: 700; box-shadow: 0 0 0 1px rgba(31, 26, 22, 0.055), 0 1px 2px rgba(31, 26, 22, 0.06); }
  .ico { display: flex; color: var(--ink3); }
  .sel .ico { color: var(--ink); }
  .nl { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  .pages { flex: 1; min-width: 0; position: relative; }
  .page { position: absolute; inset: 0; overflow-y: auto; overflow-x: hidden; visibility: hidden; opacity: 0; transition: opacity 160ms var(--ease), visibility 0s 160ms; }
  .page.on { visibility: visible; opacity: 1; transition: opacity 160ms var(--ease); }
  .inner { padding: 40px 48px 48px; display: flex; flex-direction: column; max-width: 980px; }
  .ph { display: flex; align-items: flex-end; gap: 16px; margin-bottom: 18px; }
  .ph h1 { flex: 1; }
  .reset {
    border: none; background: none; color: var(--ink2); text-decoration: underline; text-underline-offset: 4px; text-decoration-color: #d8cfc3;
    cursor: pointer; padding: 6px 0; white-space: nowrap;
  }
  .reset:hover { color: var(--ink); }
  .sec { margin: 18px 0 8px 4px; text-transform: uppercase; letter-spacing: 0.06em; }
  :lang(zh) .sec { text-transform: none; letter-spacing: 0.02em; }
  .card.gap { margin-top: 14px; }
  .card { background: var(--white); border: 1px solid var(--line); border-radius: 16px; padding: 4px 22px; }
  .row { display: flex; align-items: center; gap: 16px; padding: 16px 0; min-height: calc(var(--fs) * 3.2); }
  .row + .row { border-top: 1px solid var(--line); }
  .row.col { flex-direction: column; align-items: stretch; gap: 10px; }
  .row.wrap { flex-wrap: wrap; justify-content: space-between; row-gap: 10px; }
  .line { display: flex; align-items: center; gap: 10px; }
  .label { flex: 1; min-width: 0; color: var(--ink); }
  .nowrap { white-space: nowrap; flex: 0 1 auto; }
  .labels { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .labels .label { flex: none; }
  .value { font-weight: 700; color: var(--ink); font-variant-numeric: tabular-nums; }
  .note { color: var(--ink2); }
  .grow { flex: 1; min-width: 0; }
  .ends { display: flex; justify-content: space-between; color: var(--ink2); margin-top: -4px; }
  .sw-row { cursor: pointer; }
  .sw-row.off { cursor: default; }
  .sw-row.off .label { color: var(--ink2); }
  .dot { width: 10px; height: 10px; border-radius: 50%; flex: none; transition: background-color 200ms; }
  .state { flex: none; }
  .chip {
    align-self: flex-start; background: var(--paper2); border-radius: 12px; padding: 10px 14px; color: var(--body); line-height: 1.35;
    opacity: 0; transition: opacity 200ms var(--ease);
  }
  .chip.shown { opacity: 1; }
  .times { gap: 12px; flex-wrap: wrap; transition: opacity 160ms; }
  .times.dim { opacity: 0.45; }
  .screen {
    background: var(--paper); border: 2px solid var(--line); border-radius: 14px; padding: 12px;
    display: grid; grid-template: repeat(3, 1fr) / repeat(3, 1fr);
  }
  .spot {
    border-radius: 50%; border: 1px solid var(--line); background: var(--white); color: var(--ink2); cursor: pointer;
    display: flex; align-items: center; justify-content: center; line-height: 1; padding: 0;
    transition: background-color 120ms, color 120ms, border-color 120ms;
  }
  .spot:hover { background: var(--paper2); color: var(--ink); border-color: var(--ink3); }
  .lock { display: flex; align-items: center; gap: 8px; margin: 14px 4px 0; }
  .running, .copied { opacity: 0; transition: opacity 200ms var(--ease); }
  .running.shown, .copied.shown { opacity: 1; }
  .check { align-items: flex-start; min-height: 0; padding: 12px 0; }
  .mark { flex: none; color: var(--ink3); margin-top: 0.12em; }
  .mark.ok { color: var(--sage); }
  .mark.bad { color: var(--care); }
  .pending .value { color: var(--ink3); font-weight: 400; }

  .scrim {
    position: fixed; inset: 0; background: rgba(31, 26, 22, 0.22); display: flex; align-items: center; justify-content: center;
    opacity: 0; visibility: hidden; transition: opacity 180ms var(--ease), visibility 0s 180ms;
  }
  .scrim.on { opacity: 1; visibility: visible; transition: opacity 180ms var(--ease); }
</style>
