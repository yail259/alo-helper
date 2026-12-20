<script lang="ts">
  // Full-screen scam cover (ui.md §10). A poster, so centred. Never takes focus (the fake page keeps
  // the keyboard); ignores keys. Headline in the display serif (§21 #12).
  import { onMount } from 'svelte';
  import AloFace from '$lib/components/AloFace.svelte';
  import Button from '$lib/components/Button.svelte';
  import { call, connect } from '$lib/bridge';
  import { coverFixture } from '$lib/fixtures';
  import { t } from '$lib/words';
  import type { CoverState } from '$lib/types';

  let s: CoverState = $state(coverFixture('', 'en', 22));
  const fs = $derived(s.fontSize);
  const box = $derived(s.primary ?? null);

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<CoverState>('cover', (n) => (s = n)).then((f) => (off = f));
    const block = (e: KeyboardEvent) => e.preventDefault();
    window.addEventListener('keydown', block, true);
    return () => { off?.(); window.removeEventListener('keydown', block, true); };
  });
</script>

<div class="sheet" class:on={s.visible} lang={s.lang}>
  <div
    class="content"
    style:left={box ? `${box.x}px` : '0'}
    style:top={box ? `${box.y}px` : '0'}
    style:width={box ? `${box.w}px` : '100%'}
    style:height={box ? `${box.h}px` : '100%'}
    style:--inset="max(40px, 12.5%)"
    style:gap="{Math.round(fs * 1.1)}px"
  >
    <AloFace face="worried" size={Math.round(fs * 6)} crop="tight" />
    <h1 class="headline" style:font-size="{Math.round(fs * 2.2)}px">{t('cover.headline', s.lang)}</h1>
    <p class="line" style:font-size="{fs + 6}px">{t('cover.line', s.lang)}</p>
    <div class="buttons" style:gap="{fs}px" style:margin-top="{fs}px">
      <Button kind="amber" size={fs + 6} focusable={false} onclick={() => call('cover_close_page')}>{t('cover.close', s.lang)}</Button>
      <Button kind="quiet" size={fs + 6} focusable={false} onclick={() => call('cover_call_helper')}>{t('cover.call', s.lang, { helper: s.helper })}</Button>
    </div>
    <button class="dismiss" tabindex="-1" style:font-size="{fs}px" onmousedown={(e) => e.preventDefault()} onclick={() => call('cover_dismiss')}>{t('cover.dismiss', s.lang)}</button>
  </div>
</div>

<style>
  .sheet { position: fixed; inset: 0; background: rgba(140, 52, 33, 0.92); opacity: 0; transition: opacity 220ms var(--ease); }
  .sheet.on { opacity: 1; }
  .content {
    position: absolute; display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center;
    padding: 40px var(--inset);
  }
  .headline { font-family: var(--display); color: var(--cream); line-height: 1.2; max-width: 22em; text-wrap: balance; }
  .line { font-family: var(--fonts); color: var(--cream); line-height: 1.45; max-width: 30em; text-wrap: balance; opacity: 0.95; }
  .buttons { display: flex; flex-wrap: wrap; justify-content: center; }
  .dismiss {
    border: none; background: transparent; color: var(--cream); font-family: var(--fonts); text-decoration: underline;
    text-underline-offset: 4px; padding: 10px 18px; border-radius: 10px; cursor: pointer; transition: background-color 120ms;
  }
  .dismiss:hover { color: #fff; background: rgba(255, 250, 242, 0.12); }
</style>
