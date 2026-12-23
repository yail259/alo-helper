<script lang="ts">
  // The listening pill (ui.md §6). One fixed width for every state (the widest word and chip are
  // stacked invisibly), so it never jumps between listen / hold / think (§21 #9). Clicks pass
  // through everything except the chip: we report the chip's rect with hit_rects.
  import { onMount, tick } from 'svelte';
  import { call, connect, hitRects } from '$lib/bridge';
  import { pillFixture } from '$lib/fixtures';
  import { pillGeom } from '$lib/sizes';
  import { t } from '$lib/words';
  import type { PillState } from '$lib/types';

  let s: PillState = $state(pillFixture('listen', 'en', 22));
  const g = $derived(pillGeom(s.fontSize));
  const fsL = $derived(g.fs + 2);
  const on = $derived(s.state !== 'off');
  // remember the last visible state so it doesn't blank while fading out
  let shownState: 'listen' | 'hold' | 'think' | 'help' = $state('listen');
  $effect(() => { if (s.state !== 'off') shownState = s.state; });

  const words = $derived([
    { k: 'listen', text: t('pill_listen', s.lang) },
    { k: 'hold', text: t('pill_hold', s.lang) },
    { k: 'think', text: t('pill_think', s.lang) },
    { k: 'help', text: t('pill_help', s.lang) },
  ]);
  const chipKey = $derived(shownState === 'listen' ? 'done' : shownState === 'think' || shownState === 'help' ? 'stop' : '');

  // bars: 18 values shifting left, new value at the right (dB mapping, falls gently)
  const N = 18;
  let bars: number[] = $state(Array(N).fill(0));
  let latest = 0;
  function onLevel(rms: number) {
    latest = Math.max(0, Math.min(1, (20 * Math.log10(Math.max(rms, 1e-6)) + 55) / 40));
  }
  $effect(() => {
    if (shownState === 'think' || shownState === 'help' || !on) return;
    const id = setInterval(() => {
      const last = bars[N - 1];
      const v = Math.max(latest, last * 0.6);
      bars = [...bars.slice(1), v];
      latest = 0;
    }, 33);
    return () => clearInterval(id);
  });

  let chip: HTMLButtonElement | undefined = $state();
  $effect(() => {
    void chipKey; void s.lang; void g;
    void tick().then(() => {
      if (!chip || !chipKey || !on) { hitRects('pill', []); return; }
      const r = chip.getBoundingClientRect();
      hitRects('pill', [{ x: r.left, y: r.top, w: r.width, h: r.height }]);
    });
  });

  function press() {
    if (s.state === 'listen') void call('finish_talking');
    else if (s.state === 'think') void call('stop_now');
    else if (s.state === 'help') void call('stop_help');
  }

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<PillState>('pill', (n) => (s = n), onLevel).then((f) => (off = f));
    return () => off?.();
  });
</script>

<div class="win" lang={s.lang}>
  <div
    class="pill"
    class:on
    style:height="{g.h}px"
    style:border-radius="{g.h / 2}px"
    style:padding-left="{g.h / 2 - 11}px"
    style:padding-right="{Math.round(g.h * 0.18)}px"
    style:font-size="{fsL}px"
  >
    <span class="dot" aria-hidden="true"><span class="glow"></span></span>
    <span class="stack vis" aria-hidden="true">
      <span class="bars" class:on={shownState === 'listen' || shownState === 'hold'}>
        {#each bars as v, i (i)}<i style:height="{Math.max(4, 0.55 * g.h * v)}px"></i>{/each}
      </span>
      <span class="dots" class:on={shownState === 'think'}><i></i><i></i><i></i></span>
    </span>
    <span class="stack word">
      {#each words as w (w.k)}<span class:on={w.k === shownState}>{w.text}</span>{/each}
    </span>
    <span class="gap"></span>
    <span class="stack chipstack">
      {#each ['done', 'stop'] as k (k)}
        {#if k === chipKey}
          <button
            bind:this={chip}
            class="chip on"
            tabindex="-1"
            onmousedown={(e) => e.preventDefault()}
            onclick={press}
            style:height="{g.h - 16}px"
            style:border-radius="{(g.h - 16) / 2}px"
            style:padding="0 {Math.round(g.fs * 0.8)}px"
          >{t(k === 'done' ? 'done_talking' : 'stop', s.lang)}</button>
        {:else}
          <span class="chip ghost" style:height="{g.h - 16}px" style:padding="0 {Math.round(g.fs * 0.8)}px">{t(k === 'done' ? 'done_talking' : 'stop', s.lang)}</span>
        {/if}
      {/each}
    </span>
  </div>
</div>

<style>
  .win { position: fixed; inset: 0; display: flex; align-items: center; justify-content: center; padding: 14px 20px 26px; pointer-events: none; }
  .pill {
    display: flex; align-items: center; background: var(--ink); color: var(--cream); font-weight: 700; white-space: nowrap; line-height: 1;
    box-shadow: 0 4px 10px rgba(0, 0, 0, 0.22), 0 1px 2px rgba(0, 0, 0, 0.2);
    opacity: 0; transition: opacity 160ms var(--ease);
  }
  .pill.on { opacity: 1; }
  .dot { position: relative; width: 22px; height: 22px; flex: none; margin-right: 14px; }
  .dot::after { content: ''; position: absolute; inset: 2px; border-radius: 50%; background: var(--amber); }
  .glow { position: absolute; inset: -4px; border-radius: 50%; background: var(--amber); animation: breathe 1s ease-in-out infinite alternate; }
  @keyframes breathe { from { transform: scale(0.73); opacity: 0.25; } to { transform: scale(1); opacity: 0.5; } }
  .word { margin-left: 18px; }
  .vis { width: 124px; height: 100%; align-items: center; }
  .bars { display: flex; align-items: center; gap: 3px; height: 100%; }
  .bars i { display: block; width: 4px; border-radius: 2px; background: var(--amber); transition: height 33ms linear; }
  .dots { display: flex; gap: 8px; align-items: center; padding-left: 8px; }
  .dots i { width: 10px; height: 10px; border-radius: 50%; background: var(--cream); animation: dot 1s ease-in-out infinite; }
  .dots i:nth-child(2) { animation-delay: 0.11s; }
  .dots i:nth-child(3) { animation-delay: 0.22s; }
  @keyframes dot { 0%, 100% { opacity: 0.35; } 40% { opacity: 1; } }
  .gap { flex: 1; min-width: 14px; }
  .chipstack { justify-items: end; }
  .chip {
    display: inline-flex; align-items: center; justify-content: center; border: none; background: var(--cream); color: var(--ink);
    font: inherit; font-weight: 700; cursor: pointer; pointer-events: auto; transition: background-color 120ms;
  }
  .chip:hover { background: var(--paper2); }
  .ghost { visibility: hidden; }
</style>
