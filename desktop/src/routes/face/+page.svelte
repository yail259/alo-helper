<script lang="ts">
  // Alo in the corner (ui.md §3). Fixed window; the label pill has a fixed width (widest label in both
  // languages) and cross-fades text and colour, so nothing jumps (§21 #1).
  import { onMount, untrack } from 'svelte';
  import AloFace from '$lib/components/AloFace.svelte';
  import { call, connect, dragWindow, hitRects } from '$lib/bridge';
  import { faceFixture } from '$lib/fixtures';
  import { faceGeom } from '$lib/sizes';
  import { t } from '$lib/words';
  import type { Face, FaceState } from '$lib/types';

  let s: FaceState = $state(faceFixture('idle', 'en', 22));
  const g = $derived(faceGeom(s.fontSize));

  // smoothed level (§3.3): level = level*0.5 + new*0.5
  let level = $state(0);
  $effect(() => {
    const nv = s.state === 'listening' ? s.level : 0;
    level = s.state === 'listening' ? untrack(() => level) * 0.5 + nv * 0.5 : 0;
  });

  const face: Face = $derived(
    s.state === 'missed' ? 'worried'
    : s.acting || s.state === 'talking' ? 'talking'
    : s.mode === 'busy' || s.state === 'listening' || s.state === 'thinking' ? 'listening'
    : 'idle',
  );

  type LabelKey = 'ask' | 'stop' | 'done';
  const label: LabelKey = $derived(
    s.mode === 'busy' || s.mode === 'speaking' ? 'stop' : s.mode === 'done' && !s.holding ? 'done' : 'ask',
  );
  const labelText = (k: LabelKey, lang: 'en' | 'zh') =>
    t(k === 'ask' ? 'ask_alo' : k === 'stop' ? 'stop' : 'done_talking', lang);
  const allLabels: { k: LabelKey; lang: 'en' | 'zh' }[] = [];
  for (const k of ['ask', 'stop', 'done'] as LabelKey[]) for (const lang of ['en', 'zh'] as const) allLabels.push({ k, lang });

  const hideShown = $derived(s.hideShown && s.mode === 'idle' && !s.acting && s.state === 'idle');
  const visible = $derived(s.visible !== false);

  // geometry in window px
  const cx = $derived(g.w / 2);
  const faceTop = $derived(g.top);
  const side = $derived(Math.max(32, g.facePx * 0.3));
  // listening ring (§3.3): face rect grown by (grow - 6), grow = 3 + level*14
  const ringR = $derived(g.facePx / 2 + (3 + level * 14) - 6);
  const ringW = $derived(3 + level * 5);

  let down = $state(false);
  let hover = $state(false);
  let holdTimer: ReturnType<typeof setTimeout> | undefined;
  let held = false;
  let start = { x: 0, y: 0 };
  let tracking = false;

  function onDown(e: PointerEvent) {
    if (e.button === 2) return;
    if (e.button === 1) { void dragWindow('face'); return; }
    if (e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    tracking = true;
    held = false;
    down = true;
    start = { x: e.screenX, y: e.screenY };
    clearTimeout(holdTimer);
    holdTimer = setTimeout(() => {
      held = true;
      void call('face_hold_start');
    }, 450);
  }
  function onMove(e: PointerEvent) {
    if (!tracking || held) return;
    if (Math.abs(e.screenX - start.x) + Math.abs(e.screenY - start.y) >= 8) {
      clearTimeout(holdTimer);
      tracking = false;
      down = false;
      void dragWindow('face');
    }
  }
  function onUp() {
    if (!tracking) return;
    tracking = false;
    clearTimeout(holdTimer);
    down = false;
    if (held) void call('face_hold_end');
    else void call('face_click');
    held = false;
  }
  function onCancel() {
    if (tracking && held) void call('face_hold_end');
    tracking = false;
    held = false;
    down = false;
    clearTimeout(holdTimer);
  }
  function onMenu(e: MouseEvent) {
    e.preventDefault();
    const r = window.devicePixelRatio || 1;
    void call('face_menu', { x: Math.round(e.screenX * r), y: Math.round(e.screenY * r) });
  }
  function onHide(e: PointerEvent) {
    e.stopPropagation();
    if (e.button === 0) void call('hide_hour');
  }

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<FaceState>('face', (n) => (s = n)).then((f) => (off = f));
    return () => off?.();
  });

  $effect(() => {
    const gg = g;
    hitRects('face', [
      { x: (gg.w - gg.facePx) / 2, y: gg.top, w: gg.facePx, h: gg.facePx },
      { x: (gg.w - gg.pillW) / 2, y: gg.pillTop, w: gg.pillW, h: gg.pillH },
    ]);
  });
</script>

<div
  class="win"
  class:shown={visible}
  role="button"
  tabindex="-1"
  aria-label={labelText(label, s.lang)}
  onpointerdown={onDown}
  onpointermove={onMove}
  onpointerup={onUp}
  onpointercancel={onCancel}
  onlostpointercapture={onCancel}
  onpointerenter={() => (hover = true)}
  onpointerleave={() => { hover = false; }}
  oncontextmenu={onMenu}
  style:--fs="{s.fontSize}px"
>
  <svg class="rings" width={g.w} height={g.h} aria-hidden="true">
    <circle
      class="ring"
      class:on={s.state === 'listening'}
      cx={cx}
      cy={faceTop + g.facePx / 2}
      r={ringR}
      stroke-width={ringW}
    />
    <g class="spin" class:on={s.state === 'thinking'} style:transform-origin="{cx}px {faceTop + g.facePx / 2}px">
      <path
        d={`M ${cx + g.facePx / 2 + 2} ${faceTop + g.facePx / 2} A ${g.facePx / 2 + 2} ${g.facePx / 2 + 2} 0 0 1 ${cx} ${faceTop + g.facePx + 2}`}
        fill="none"
        stroke="var(--amber)"
        stroke-width="4"
        stroke-linecap="round"
      />
    </g>
  </svg>

  <div class="face" class:down style:left="{(g.w - g.facePx) / 2}px" style:top="{faceTop}px" style:width="{g.facePx}px" style:height="{g.facePx}px">
    <AloFace {face} size={g.facePx} crop="full" />
  </div>

  <div
    class="pill {label}"
    class:hover
    style:top="{g.pillTop}px"
    style:height="{g.pillH}px"
    style:border-radius="{g.pillH / 2}px"
    style:padding="0 {g.pillH / 2}px"
    style:font-size="{g.labelFs}px"
  >
    <div class="stack">
      {#each allLabels as l (l.k + l.lang)}
        <span class:on={l.k === label && l.lang === s.lang} lang={l.lang}>{labelText(l.k, l.lang)}</span>
      {/each}
    </div>
  </div>

  <button
    class="hide"
    class:on={hideShown}
    tabindex="-1"
    aria-label={t('hide_hour', s.lang)}
    onpointerdown={onHide}
    style:left="{(g.w + g.facePx) / 2 - side + 4}px"
    style:top="{Math.max(0, faceTop - 10)}px"
    style:width="{side}px"
    style:height="{side}px"
  >
    <svg viewBox="0 0 32 32" width={side - 8} height={side - 8} aria-hidden="true">
      <circle cx="16" cy="16" r="15" fill="var(--cream)" stroke="#d0c9bf" stroke-width="1.5" />
      <path d="M11.5 11.5l9 9M20.5 11.5l-9 9" stroke="var(--ink2)" stroke-width="2.4" stroke-linecap="round" />
    </svg>
  </button>
</div>

<style>
  .win { position: fixed; inset: 0; cursor: pointer; opacity: 0; transition: opacity 180ms var(--ease); touch-action: none; }
  .win.shown { opacity: 1; }
  .rings { position: absolute; inset: 0; overflow: visible; pointer-events: none; }
  .ring { fill: none; stroke: var(--amber); opacity: 0; transition: r 90ms linear, stroke-width 90ms linear, opacity 200ms var(--ease); }
  .ring.on { opacity: 1; }
  .spin { opacity: 0; transition: opacity 200ms var(--ease); animation: spin 1.5s linear infinite; }
  .spin.on { opacity: 1; }
  @keyframes spin { to { transform: rotate(360deg); } }
  .face { position: absolute; transition: transform 90ms var(--ease); }
  .face.down { transform: scale(0.93); }
  .pill {
    position: absolute; left: 50%; transform: translateX(-50%);
    display: flex; align-items: center; justify-content: center;
    color: #fff; font-weight: 700; white-space: nowrap; line-height: 1;
    background: var(--ink); transition: background-color 200ms var(--ease);
    box-shadow: 0 2px 8px rgba(31, 26, 22, 0.18);
  }
  .pill .stack { justify-items: center; }
  .pill.ask { background: var(--ink); }
  .pill.stop { background: var(--care); }
  .pill.done { background: var(--sage); }
  .pill.ask.hover { background: #1b1713; }
  .pill.stop.hover { background: #a03a25; }
  .pill.done.hover { background: #457855; }
  .hide {
    position: absolute; border: none; background: none; padding: 0; display: flex; align-items: center; justify-content: center;
    opacity: 0; pointer-events: none; transition: opacity 180ms var(--ease);
  }
  .hide.on { opacity: 1; pointer-events: auto; }
  .hide:hover circle { fill: var(--paper2); }
</style>
