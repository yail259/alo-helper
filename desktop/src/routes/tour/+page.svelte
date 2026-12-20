<script lang="ts">
  // First-run tour (ui.md §14). Every step's title and text are stacked in one cell, so the card is
  // the size of the tallest step and steps soften in (§21 #17). Buttons keep the width of their
  // widest label, so nothing moves between steps.
  import { onMount } from 'svelte';
  import AloFace from '$lib/components/AloFace.svelte';
  import Button from '$lib/components/Button.svelte';
  import Card from '$lib/components/Card.svelte';
  import { call, connect } from '$lib/bridge';
  import { tourFixture } from '$lib/fixtures';
  import { tourGeom, cardFace } from '$lib/sizes';
  import { pick, t, tourSteps } from '$lib/words';
  import type { Face, TourState } from '$lib/types';

  let s: TourState = $state(tourFixture('0', 'en', 22));
  let step = $state(0);
  const g = $derived(tourGeom(s.fontSize));
  const fs = $derived(g.fs);
  const last = $derived(step === tourSteps.length - 1);
  let done = $state(false);

  function finish(wantSetup: boolean) {
    if (done) return;
    done = true;
    void call('tour_done', { wantSetup });
  }
  function next() {
    if (last) finish(true);
    else step += 1;
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' || e.key === 'ArrowRight') { e.preventDefault(); next(); }
    else if (e.key === 'Escape') { e.preventDefault(); finish(false); }
  }

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<TourState>('tour', (n) => {
      s = n;
      if (typeof n.step === 'number') step = n.step;
      done = false;
    }).then((f) => (off = f));
    return () => off?.();
  });
</script>

<svelte:window onkeydown={onKey} />

<div lang={s.lang} class="root">
  <Card>
    <header class="head">
      <div class="stack faces">
        {#each tourSteps as st, i (i)}<div class:on={i === step}><AloFace face={st.face as Face} size={cardFace(fs)} blink={i === step} /></div>{/each}
      </div>
      <div class="stack" style:width="{g.textW - cardFace(fs) - 16}px">
        {#each tourSteps as st, i (i)}<h1 class="t-headline" class:on={i === step} style:font-size="{Math.floor(fs * 1.45)}px">{pick(st.title, s.lang)}</h1>{/each}
      </div>
    </header>
    <div class="stack words" style:width="{g.textW}px">
      {#each tourSteps as st, i (i)}<p class="t-body" class:on={i === step} style:font-size="{fs}px">{pick(st.text, s.lang)}</p>{/each}
    </div>
    <div class="dots" aria-hidden="true">
      {#each tourSteps as _, i (i)}<span class:on={i === step} style:width="{Math.max(10, fs * 0.5)}px" style:height="{Math.max(10, fs * 0.5)}px"></span>{/each}
    </div>
    <div class="grow"></div>
    <div class="actions">
      <Button kind="soft" size={fs} onclick={() => finish(false)}>
        <span class="stack"><span class:on={!last}>{t('tour.skip', s.lang)}</span><span class:on={last}>{t('tour.later', s.lang)}</span></span>
      </Button>
      <span class="grow"></span>
      <Button kind="main" size={fs} onclick={next}>
        <span class="stack"><span class:on={!last}>{t('tour.next', s.lang)}</span><span class:on={last}>{t('tour.voice', s.lang)}</span></span>
      </Button>
    </div>
  </Card>
</div>

<style>
  .root { position: fixed; inset: 0; }
  .head { display: flex; align-items: center; gap: 16px; margin-bottom: 16px; }
  .faces { flex: none; }
  .head .stack > * { align-self: center; }
  .words { margin-bottom: 20px; }
  .dots { display: flex; gap: 10px; }
  .dots span { border-radius: 50%; background: var(--line); transition: background-color 200ms var(--ease); }
  .dots span.on { background: var(--amber); }
  .grow { flex: 1; }
  .actions { display: flex; align-items: center; gap: 8px; }
  .actions .stack { justify-items: center; }
</style>
