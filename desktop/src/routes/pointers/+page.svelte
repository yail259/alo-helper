<script lang="ts">
  // Rings on the button Alo means (ui.md §9). Click-through, full primary screen. Points arrive in
  // physical px; we divide by devicePixelRatio. A slow halo breath helps the eye find them.
  import { onMount } from 'svelte';
  import { connect } from '$lib/bridge';
  import { pointerFixture } from '$lib/fixtures';
  import type { PointersState } from '$lib/types';

  let s: PointersState = $state(pointerFixture('', 'en', 22));
  const fs = $derived(s.fontSize ?? 22);
  let W = $state(1280);
  let H = $state(720);
  const dpr = typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1;
  const pts = $derived((s.points ?? []).map((p) => ({ ...p, x: p.x / dpr, y: p.y / dpr })));

  function labelPos(p: { x: number; y: number }, w: number, h: number) {
    let y = p.y + 50;
    if (y + h > H - 4) y = p.y - 50 - h;
    const x = Math.max(4, Math.min(W - w - 4, p.x - w / 2));
    return { x, y };
  }
  const est = (text: string) => Math.round([...text].reduce((a, c) => a + (/[\u2e80-\uffef]/.test(c) ? 1 : 0.56), 0) * fs);
  const lh = $derived(Math.round(fs * 1.25) + 16);

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<PointersState>('pointers', (n) => (s = n)).then((f) => (off = f));
    return () => off?.();
  });
</script>

<svelte:window bind:innerWidth={W} bind:innerHeight={H} />

<div class="win">
  <svg width={W} height={H} aria-hidden="true">
    {#each pts as p, i (i + ':' + p.x + ',' + p.y)}
      <g class="ring">
        <circle class="halo" cx={p.x} cy={p.y} r="38" fill="none" stroke="rgba(255,250,242,0.78)" stroke-width="16" style:transform-origin="{p.x}px {p.y}px" />
        <circle cx={p.x} cy={p.y} r="38" fill="none" stroke="var(--ink)" stroke-width="11" />
        <circle cx={p.x} cy={p.y} r="38" fill="none" stroke="var(--amber)" stroke-width="7" />
      </g>
    {/each}
  </svg>
  {#each pts as p, i (i + ':' + p.x + ',' + p.y)}
    {#if p.label}
      {@const w = est(p.label) + 32}
      {@const pos = labelPos(p, w, lh)}
      <div class="label" style:left="{pos.x}px" style:top="{pos.y}px" style:height="{lh}px" style:border-radius="{lh / 2}px" style:font-size="{fs}px">{p.label}</div>
    {/if}
  {/each}
</div>

<style>
  .win { position: fixed; inset: 0; pointer-events: none; }
  svg { position: absolute; inset: 0; }
  .ring { animation: in 220ms var(--ease) both; }
  .halo { animation: breathe 1.6s ease-in-out infinite alternate; }
  @keyframes in { from { opacity: 0; } to { opacity: 1; } }
  @keyframes breathe { from { stroke-width: 16; } to { stroke-width: 22; } }
  .label {
    position: absolute; display: flex; align-items: center; justify-content: center; padding: 0 16px; white-space: nowrap;
    background: var(--ink); color: var(--cream); font-family: var(--fonts); font-weight: 700; animation: in 220ms var(--ease) both;
  }
</style>
