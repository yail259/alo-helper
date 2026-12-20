<script lang="ts">
  // ui.md §17.4: amber fill on a LINE track. `rms` applies the dB mapping (-60 dB empty, -10 dB full)
  // with a gentle fall; `value` sets the fraction directly.
  import { untrack } from 'svelte';
  let { rms = null, value = null, height = 6 }: { rms?: number | null; value?: number | null; height?: number } = $props();
  let shown = $state(0);
  $effect(() => {
    if (value !== null && value !== undefined) { shown = value; return; }
    if (rms === null || rms === undefined) return;
    const v = Math.max(0, Math.min(1, (20 * Math.log10(Math.max(rms, 1e-6)) + 60) / 50));
    const prev = untrack(() => shown);
    shown = Math.max(v, prev * 0.85);
  });
  const pct = $derived(Math.max(0, Math.min(1, shown)));
</script>

<div class="track" style:height="{height}px" style:border-radius="{height / 2}px">
  <div class="fill" class:empty={pct <= 0.01} style:width="max({height}px, {pct * 100}%)" style:border-radius="{height / 2}px"></div>
</div>

<style>
  .track { width: 100%; background: var(--line); position: relative; }
  .fill { position: absolute; left: 0; top: 0; bottom: 0; background: var(--amber); transition: width 90ms linear, opacity 120ms; }
  .fill.empty { opacity: 0; }
</style>
