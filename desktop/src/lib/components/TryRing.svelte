<script lang="ts">
  // ui.md §17.3, one 40 px ring: wait (number), listen (pulsing amber), hit (sage tick), miss (clay ×).
  import type { Ring } from '../types';
  let { state = 'wait', n = 1 }: { state?: Ring; n?: number } = $props();
  const k = 6.4;
</script>

<svg width="50" height="50" viewBox="-5 -5 50 50" class="ring {state}" aria-hidden="true">
  <circle class="halo" cx="20" cy="20" r="19" />
  <circle class="base" cx="20" cy="20" r="18" />
  <text class="num" x="20" y="20" text-anchor="middle" dominant-baseline="central">{n}</text>
  <path class="tick" d={`M${20 - 1.1 * k} 20L${20 - 0.25 * k} ${20 + 0.85 * k}L${20 + 1.2 * k} ${20 - 0.8 * k}`} />
  <path class="cross" d={`M${20 - k} ${20 - k}L${20 + k} ${20 + k}M${20 + k} ${20 - k}L${20 - k} ${20 + k}`} />
</svg>

<style>
  .ring { flex: none; overflow: visible; }
  circle, path, text { transition: opacity 200ms var(--ease), fill 200ms var(--ease), stroke 200ms var(--ease); }
  .base { fill: var(--cream); stroke: var(--line); stroke-width: 2; }
  .halo { fill: var(--amber); opacity: 0; transform-origin: 20px 20px; }
  .num { font: 700 14px var(--fonts); fill: var(--ink3); opacity: 0; }
  .tick, .cross { fill: none; stroke-width: 3; stroke-linecap: round; stroke-linejoin: round; opacity: 0; }
  .tick { stroke: var(--sage); }
  .cross { stroke: var(--clay); }
  .wait .num { opacity: 1; }
  .listen .base { stroke: var(--amber); stroke-width: 3; }
  .listen .halo { animation: glow 0.67s linear infinite alternate; }
  @keyframes glow { from { opacity: 0.14; transform: scale(1.05); } to { opacity: 0.28; transform: scale(1.26); } }
  .hit .base { fill: var(--sage-bg); stroke: var(--sage-bg); }
  .hit .tick { opacity: 1; }
  .miss .base { fill: var(--clay-bg); stroke: var(--clay-bg); }
  .miss .cross { opacity: 1; }
</style>
