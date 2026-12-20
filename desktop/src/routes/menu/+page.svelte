<script lang="ts">
  // Alo's menus: big, warm rows instead of Windows' tiny native menu. kind 'face' = right-click on Alo,
  // 'tray' = right-click on the icon by the clock. The core sizes and shows this window beside the
  // pointer and hides it when she picks something, presses Escape or clicks elsewhere.
  import { onMount } from 'svelte';
  import { call, connect } from '$lib/bridge';
  import { t } from '$lib/words';
  import type { Lang } from '$lib/words';

  interface MenuState { lang: Lang; fontSize: number; kind?: 'face' | 'tray'; paused?: boolean }
  let s: MenuState = $state({ lang: 'en', fontSize: 22, kind: 'face', paused: false });
  const fs = $derived(Math.min(30, Math.max(18, s.fontSize)));

  const spots = [
    { id: 'top-left', arrow: '↖' },
    { id: 'top-right', arrow: '↗' },
    { id: 'bottom-left', arrow: '↙' },
    { id: 'bottom-right', arrow: '↘' },
  ];

  function pick(id: string) {
    void call('menu_pick', { id });
  }

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<MenuState>('menu', (n) => (s = n)).then((f) => (off = f));
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') pick('close');
    };
    window.addEventListener('keydown', onKey);
    return () => {
      off?.();
      window.removeEventListener('keydown', onKey);
    };
  });
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="wrap" onclick={(e) => { if (e.target === e.currentTarget) pick('close'); }}>
  <div class="card" style:font-size="{fs}px" style:--fs="{fs}px">
  {#if s.kind === 'tray'}
    <button class="row" onclick={() => pick('tray:ask')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 5h16v11H9l-5 4z" /></svg>
      <span>{t('tray.ask', s.lang)}</span>
    </button>
    <button class="row" onclick={() => pick('tray:settings')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3.2" /><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1" /></svg>
      <span>{t('tray.settings', s.lang)}</span>
    </button>
    <button class="row" onclick={() => pick('tray:voice')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><rect x="9" y="3" width="6" height="11" rx="3" /><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21" /></svg>
      <span>{t('tray.voice', s.lang)}</span>
    </button>
    <button class="row" onclick={() => pick('tray:test')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9" /><path d="m8 12.5 2.8 2.8L16.5 9" /></svg>
      <span>{t('tray.test', s.lang)}</span>
    </button>
    <button class="row" onclick={() => pick('tray:tour')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9" /><path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6v.6M12 17.2v.1" /></svg>
      <span>{t('tray.tour', s.lang)}</span>
    </button>
    <div class="line"></div>
    <button class="row" onclick={() => pick('tray:pause')}>
      {#if s.paused}
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
      {:else}
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6z" /><path d="M4 20 20 4" /></svg>
      {/if}
      <span>{t(s.paused ? 'tray.resume' : 'tray.pause', s.lang)}</span>
    </button>
    <button class="row" onclick={() => pick('tray:off')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v8" /><path d="M6.6 6.6a7.5 7.5 0 1 0 10.8 0" /></svg>
      <span>{t('tray.off', s.lang)}</span>
    </button>
  {:else}
    <button class="row" onclick={() => pick('settings')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3.2" /><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1" /></svg>
      <span>{t('settings', s.lang)}</span>
    </button>
    <div class="move">
      <span class="label">{t('move_alo', s.lang)}</span>
      <div class="spots">
        {#each spots as sp (sp.id)}
          <button class="spot" aria-label={sp.id} onclick={() => pick('spot:' + sp.id)}>{sp.arrow}</button>
        {/each}
      </div>
    </div>
    <div class="line"></div>
    <button class="row" onclick={() => pick('hide')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6z" /><path d="M4 20 20 4" /></svg>
      <span>{t('hide_hour', s.lang)}</span>
    </button>
    <button class="row" onclick={() => pick('off')}>
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v8" /><path d="M6.6 6.6a7.5 7.5 0 1 0 10.8 0" /></svg>
      <span>{t('tray.off', s.lang)}</span>
    </button>
  {/if}
  </div>
</div>

<style>
  :global(html), :global(body) { background: transparent; margin: 0; overflow: hidden; }
  .wrap { padding: 16px 26px 36px; box-sizing: border-box; height: 100vh; } /* shadow room: matches MARGIN in sizes.ts */
  .card {
    background: var(--cream); border-radius: 18px; box-shadow: var(--shadow); border: 1px solid var(--edge);
    padding: 8px; font-family: var(--fonts); color: var(--ink); display: flex; flex-direction: column; gap: 2px;
  }
  .row {
    display: flex; align-items: center; gap: 14px; width: 100%; text-align: left; border: 0; background: none;
    font: inherit; color: inherit; padding: calc(var(--fs) * 0.5) calc(var(--fs) * 0.6); border-radius: 12px; cursor: pointer;
    white-space: nowrap;
  }
  .row:hover, .spot:hover { background: var(--quiet-hover); }
  .row:active, .spot:active { background: var(--paper2); }
  .icon { width: 1.1em; height: 1.1em; flex: none; fill: none; stroke: var(--ink2); stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
  .move { padding: calc(var(--fs) * 0.4) calc(var(--fs) * 0.6); display: flex; flex-direction: column; gap: 8px; }
  .label { color: var(--ink2); font-size: 0.82em; }
  .spots { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
  .spot {
    border: 1px solid var(--line); background: var(--paper); border-radius: 12px; font: inherit; font-size: 1.15em;
    color: var(--ink); height: calc(var(--fs) * 2.2); cursor: pointer;
  }
  .line { height: 1px; background: var(--line); margin: 4px 8px; }
</style>
