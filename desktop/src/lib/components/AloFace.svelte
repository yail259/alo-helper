<script lang="ts">
  // Alo's face, drawn per ui.md §2. Every layer is always present; expressions cross-fade
  // (opacity only, so changing face never flickers or shifts). Blink jitters 3-6 s (§21 #19).
  import { untrack } from 'svelte';
  import type { Face } from '../types';

  let {
    face = 'idle',
    size = 64,
    crop = 'card',
    blink = true,
    nod = 0,
    textured = true,
  }: {
    face?: Face;
    size?: number;
    /** full: the whole 120 box (corner button). card: cropped but keeps the sound arcs (§21 #4). tight: 14 14 96 96. */
    crop?: 'full' | 'card' | 'tight';
    blink?: boolean;
    nod?: number;
    textured?: boolean;
  } = $props();

  const uid = $props.id();
  const k = `alo-k-${uid}`;
  const sh = `alo-sh-${uid}`;
  const gl = `alo-gl-${uid}`;

  const viewBox = $derived(crop === 'full' ? '0 0 120 120' : crop === 'tight' ? '14 14 96 96' : '2 8 108 108');

  let blinking = $state(false);
  const openEyes = $derived(face === 'listening' || face === 'worried');
  const shut = $derived(!openEyes || blinking);

  $effect(() => {
    if (!blink) return;
    let t: ReturnType<typeof setTimeout>;
    const next = () => {
      t = setTimeout(() => {
        blinking = true;
        t = setTimeout(() => {
          blinking = false;
          next();
        }, 160);
      }, 3000 + Math.random() * 3000);
    };
    next();
    return () => clearTimeout(t);
  });

  let el: SVGSVGElement | undefined = $state();
  let lastNod = untrack(() => nod);
  $effect(() => {
    const n = nod;
    if (n !== lastNod && el) {
      lastNod = n;
      const d = size / 8; // 8 px at a 64 px face, scaled
      el.animate(
        [{ transform: 'translateY(0)' }, { transform: `translateY(${d}px)`, offset: 0.45 }, { transform: 'translateY(0)' }],
        { duration: 300, easing: 'cubic-bezier(0.45, 0, 0.55, 1)' },
      );
    }
  });

  const T = (w: number) => +(w * 0.28).toFixed(2);
</script>

{#snippet thread(d: string, w: number)}
  <path {d} fill="none" stroke="#2b2520" stroke-width={w} stroke-linecap="round" stroke-linejoin="round" />
  <path {d} fill="none" stroke="#6b5a4f" stroke-width={T(w)} stroke-linecap="round" stroke-dasharray="1.6 2.2" opacity=".8" />
{/snippet}

<svg bind:this={el} class="alo" class:blinking width={size} height={size} {viewBox} role="img" aria-label="Alo" overflow="visible">
  <defs>
    <pattern id={k} width="7" height="6" patternUnits="userSpaceOnUse">
      <rect width="7" height="6" fill="#d68a2a" />
      <ellipse cx="1.9" cy="3" rx="1.75" ry="3.3" transform="rotate(-28 1.9 3)" fill="#eda23f" />
      <ellipse cx="5.1" cy="3" rx="1.75" ry="3.3" transform="rotate(28 5.1 3)" fill="#eda23f" />
      <ellipse cx="1.6" cy="2.2" rx=".6" ry="1.6" transform="rotate(-28 1.6 2.2)" fill="#f7c574" />
      <ellipse cx="4.8" cy="2.2" rx=".6" ry="1.6" transform="rotate(28 4.8 2.2)" fill="#f7c574" />
    </pattern>
    <radialGradient id={sh} cx=".4" cy=".34" r=".72">
      <stop offset=".55" stop-color="#2b2520" stop-opacity="0" />
      <stop offset="1" stop-color="#2b2520" stop-opacity=".26" />
    </radialGradient>
    <radialGradient id={gl} cx=".5" cy=".5" r=".5">
      <stop offset="0" stop-color="#fffaf2" stop-opacity=".16" />
      <stop offset="1" stop-color="#fffaf2" stop-opacity="0" />
    </radialGradient>
  </defs>

  <!-- ball -->
  <circle cx="62" cy="62" r="44" fill="#eda23f" stroke="#eda23f" stroke-width="5.2" stroke-linecap="round" stroke-dasharray=".01 4.4" />
  <circle cx="62" cy="62" r="44" fill={textured ? `url(#${k})` : '#eda23f'} />
  <circle cx="62" cy="62" r="44" fill={`url(#${sh})`} />
  <ellipse cx="47" cy="40" rx="22" ry="14" fill={`url(#${gl})`} />

  <!-- cheeks -->
  {#each [34, 90] as x (x)}
    <ellipse cx={x} cy="71" rx="6.6" ry="4.6" fill="#e66f66" />
    <ellipse cx={x} cy="71" rx="5" ry="3.1" fill="none" stroke="#c4504a" stroke-width=".9" stroke-dasharray="1.4 1.4" />
  {/each}

  <!-- eyes -->
  <g class="l eyes" class:on={shut}>
    {@render thread('M40 61.5q7-8.5 14 0', 3.8)}
    {@render thread('M70 61.5q7-8.5 14 0', 3.8)}
  </g>
  <g class="l eyes" class:on={!shut}>
    {#each [47, 77] as x (x)}
      <ellipse cx={x} cy="59" rx="4.8" ry="6" fill="#2b2520" />
      <path d={`M${x + 1.2} 55.6l1.4 1.6`} stroke="#fff" stroke-width="1.8" stroke-linecap="round" />
    {/each}
  </g>

  <!-- brows (worried) -->
  <g class="l" class:on={face === 'worried'}>
    {@render thread('M40 51q6-1.5 11-6', 3)}
    {@render thread('M84 51q-6-1.5-11-6', 3)}
  </g>

  <!-- mouths -->
  <g class="l" class:on={face === 'idle'}>{@render thread('M54.5 73q7.5 6.5 15 0', 3.6)}</g>
  <g class="l" class:on={face === 'listening'}><ellipse cx="62" cy="75.5" rx="3.4" ry="4" fill="#2b2520" /></g>
  <g class="l" class:on={face === 'talking'}>
    <path d="M53.5 71h17q0 11.5-8.5 11.5t-8.5-11.5z" fill="#2b2520" stroke="#2b2520" stroke-width="1.6" stroke-linejoin="round" />
    <path d="M57 79.9q5-3.4 10 0q-1.8 2.6-5 2.6t-5-2.6z" fill="#e66f66" />
  </g>
  <g class="l" class:on={face === 'worried'}>{@render thread('M54 76q2.7-3 5.3 0t5.3 0t5.4 0', 3.2)}</g>

  <!-- sound arcs (listening) -->
  {#if crop !== 'tight'}
    <g class="l arcs" class:on={face === 'listening'} fill="none" stroke-linecap="round">
      <g stroke="#fffdf5" stroke-width="6"><path d="M11 55q-3.5 7 0 14" /><path d="M5 49q-5.5 13 0 26" /></g>
      <g stroke="#d68a2a" stroke-width="3" stroke-dasharray="3.2 1.6"><path d="M11 55q-3.5 7 0 14" /><path d="M5 49q-5.5 13 0 26" /></g>
    </g>
  {/if}
</svg>

<style>
  .alo { flex: none; will-change: transform; }
  .l { opacity: 0; transition: opacity 180ms var(--ease); }
  .l.on { opacity: 1; }
  /* a blink is quick, not a fade */
  .blinking .eyes, .eyes { transition-duration: 70ms; }
  .arcs.on { animation: arcs 1s var(--ease-io) infinite alternate; }
  @keyframes arcs { from { opacity: 0.55; } to { opacity: 1; } }
</style>
