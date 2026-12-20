<script lang="ts">
  // Voice setup (ui.md §17), shown as a sheet over Settings and driven by `state:setup` snapshots.
  // Fixed card size; the title softens in when it changes; the heard lines sit beside each try's
  // ring, so they are finally visible (§21 #8). Buttons per set: ready | busy | done | done_ok.
  import AloFace from './AloFace.svelte';
  import Button from './Button.svelte';
  import LevelLine from './LevelLine.svelte';
  import TryRing from './TryRing.svelte';
  import { t, type Lang } from '../words';
  import { cardFace } from '../sizes';
  import type { SetupState } from '../types';

  let {
    s, lang, fs, textW, cardH, onstart, ontry, onstop, onclose,
  }: {
    s: SetupState; lang: Lang; fs: number; textW: number; cardH: number;
    onstart: () => void; ontry: () => void; onstop: () => void; onclose: () => void;
  } = $props();

  let titleEl: HTMLElement | undefined = $state();
  let lastTitle = '';
  $effect(() => {
    const title = s.title;
    if (title !== lastTitle && titleEl && lastTitle) {
      titleEl.animate([{ opacity: 0.35 }, { opacity: 1 }], { duration: 200, easing: 'cubic-bezier(0.33, 1, 0.68, 1)' });
    }
    lastTitle = title;
  });

  const tries = $derived(s.rings.map((r, i) => ({ r, h: s.heard[i] })));
  const v = (k: string) => t('vs.' + k, lang);
  const bh = $derived(Math.round(fs * 2.5));
</script>

<div class="vs" lang={lang} style:width="{textW + 80}px" style:height="{cardH}px">
  <header class="head">
    <AloFace face={s.face} size={cardFace(fs)} nod={s.nod ?? 0} />
    <div class="titles">
      <p class="t-eyebrow eyebrow" style:font-size="{fs - 4}px">{s.eyebrow || ' '}</p>
      <h1 bind:this={titleEl} class="t-title" style:font-size="{Math.floor(fs * 1.7)}px">{s.title}</h1>
    </div>
  </header>

  <div class="stage">
    {#if s.line}<p class="t-body" style:font-size="{fs}px">{s.line}</p>{/if}
    {#if s.phrase}<p class="t-display phrase" style:font-size="{Math.floor(fs * 2.6)}px">{s.phrase}</p>{/if}
    {#if s.alt}<p class="t-note" style:font-size="{fs - 3}px">{s.alt}</p>{/if}
    {#if s.quiet !== null && s.quiet !== undefined}<LevelLine value={s.quiet} height={6} />{/if}
    {#if s.meter !== null && s.meter !== undefined}<LevelLine value={s.meter} height={8} />{/if}
    {#if tries.length}
      <ul class="tries">
        {#each tries as tr, i (i)}
          <li>
            <TryRing state={tr.r} n={i + 1} />
            <span class="heard" class:ok={tr.h?.ok} class:none={!tr.h} style:font-size="{fs - 2}px">{tr.h?.text ?? ''}</span>
          </li>
        {/each}
      </ul>
    {/if}
    {#if s.tips}<p class="tips t-body" style:font-size="{fs}px">{s.tips}</p>{/if}
  </div>

  <div class="actions" style:min-height="{bh}px">
    {#if s.buttons === 'busy'}
      <Button kind="quiet" size={fs} onclick={onstop}>{v('stop')}</Button>
    {:else}
      <Button kind="soft" size={fs} onclick={onclose}>{v('close')}</Button>
      {#if s.buttons === 'done_ok'}<Button kind="soft" size={fs} onclick={onstart}>{v('again')}</Button>{/if}
      <span class="grow"></span>
      {#if s.buttons === 'ready'}<Button kind="main" size={fs} onclick={onstart}>{v('start')}</Button>{/if}
      {#if s.buttons === 'done'}<Button kind="main" size={fs} onclick={onstart}>{v('again')}</Button>{/if}
      {#if s.buttons === 'done_ok'}<Button kind="main" size={fs} onclick={ontry}>{v('try_now')}</Button>{/if}
    {/if}
  </div>
</div>

<style>
  .vs {
    background: var(--cream); border-radius: 20px; box-shadow: inset 0 0 0 1px var(--edge), var(--shadow);
    padding: 32px 40px 36px; display: flex; flex-direction: column; gap: 18px; max-height: calc(100vh - 32px);
  }
  .head { display: flex; align-items: center; gap: 16px; }
  .titles { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .titles h1 { min-height: 2.36em; display: flex; align-items: center; }
  .eyebrow { min-height: 1.3em; }
  .stage { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 16px; }
  .phrase { white-space: nowrap; line-height: 1.05; }
  .tries { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .tries li { display: flex; align-items: center; gap: 12px; }
  .heard { color: var(--body); line-height: 1.3; }
  .heard:not(.ok) { color: var(--ink2); }
  .tips { background: var(--paper2); border-radius: 14px; padding: 12px 16px; }
  .actions { display: flex; align-items: center; gap: 8px; flex: none; }
  .grow { flex: 1; }
</style>
