<script lang="ts">
  // First-run "Almost ready!" window (ui.md §18). A normal framed window. Fixed size; the info line
  // stacks all three texts so the code box never moves. Left-aligned like every card.
  import { onMount } from 'svelte';
  import AloFace from '$lib/components/AloFace.svelte';
  import { connect } from '$lib/bridge';
  import { cardFace } from '$lib/sizes';
  import { waitingFixture } from '$lib/fixtures';
  import { t } from '$lib/words';
  import type { WaitingState } from '$lib/types';

  let s: WaitingState = $state(waitingFixture('', 'en', 22));
  const fs = $derived(s.fontSize);
  const info = $derived(s.code ? 'add_pc' : s.error ? 'no_internet_yet' : 'getting_ready');
  const code = $derived(s.code ? s.code.replace(/\s+/g, '').replace(/^(\d{3})(\d+)$/, '$1 $2') : '··· ···');

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<WaitingState>('waiting', (n) => (s = n)).then((f) => (off = f));
    return () => off?.();
  });
</script>

<main lang={s.lang} style:--fs="{fs}px">
  <header class="head">
    <AloFace face="idle" size={cardFace(fs)} />
    <h1 class="t-title" style:font-size="{Math.floor(fs * 2)}px">{t('almost', s.lang)}</h1>
  </header>
  <div class="stack">
    {#each ['getting_ready', 'add_pc', 'no_internet_yet'] as k (k)}<p class="t-body" class:on={k === info} style:font-size="{fs}px">{t(k, s.lang)}</p>{/each}
  </div>
  <div class="code stack" class:has={!!s.code}><span class="on selectable">{code}</span><span aria-hidden="true">000 000</span></div>
</main>

<style>
  main { position: fixed; inset: 0; background: var(--cream); padding: 40px; display: flex; flex-direction: column; gap: 16px; }
  .head { display: flex; align-items: center; gap: 16px; }
  .head h1 { flex: 1; min-width: 0; }
  .code {
    align-self: flex-start; margin-top: 8px; font-family: var(--fonts); font-weight: 700; font-size: 64px; letter-spacing: 12px;
    line-height: 1; padding: 18px 12px 18px 24px; border-radius: 22px; background: var(--white); color: var(--line);
    box-shadow: inset 0 0 0 2px var(--line); transition: color 200ms var(--ease), box-shadow 200ms var(--ease);
    font-variant-numeric: tabular-nums; cursor: text;
  }
  .code.has { color: var(--ink); box-shadow: inset 0 0 0 3px var(--amber); }
</style>
