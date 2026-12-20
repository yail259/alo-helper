<script lang="ts">
  // Contact sheet: every window in every state, both languages, text sizes 18 and 30 (browser only,
  // mock mode). Each window is an iframe at its real fixed size (sizes.ts), so clipping shows up
  // exactly as it would in Tauri. Filter with ?w=panel,pill&lang=zh&fs=18,30&fx=answer (&eager=1 loads every frame at once)
  import { onMount } from 'svelte';
  import { allFixtures } from '$lib/fixtures';
  import { windowSize } from '$lib/sizes';

  const WINDOWS = ['face', 'pill', 'menu', 'panel', 'tour', 'waiting', 'settings', 'cover', 'pointers'];
  const SCALE: Record<string, number> = { settings: 0.5, cover: 0.4, pointers: 0.4 };

  let wins: string[] = $state(WINDOWS);
  let langs: string[] = $state(['en', 'zh']);
  let sizes: number[] = $state([18, 30]);
  let fxFilter = $state('');
  let log: string[] = $state([]);
  let eager = $state(false);

  onMount(() => {
    document.documentElement.classList.remove('booting');
    const q = new URLSearchParams(location.search);
    if (q.get('w')) wins = q.get('w')!.split(',');
    if (q.get('lang')) langs = q.get('lang')!.split(',');
    if (q.get('fs')) sizes = q.get('fs')!.split(',').map(Number);
    if (q.get('fx')) fxFilter = q.get('fx')!;
    eager = q.get('eager') === '1';
    const onMsg = (e: MessageEvent) => {
      if (e.data?.alo === 'invoke' && e.data.cmd !== 'ui_ready' && e.data.cmd !== 'hit_rects')
        log = [`${e.data.label}: ${e.data.cmd} ${e.data.args ? JSON.stringify(e.data.args) : ''}`, ...log].slice(0, 6);
    };
    window.addEventListener('message', onMsg);
    return () => window.removeEventListener('message', onMsg);
  });

  /** window.aloCheck(): waits for every frame, then lists anything sticking out of its window or overflowing. */
  async function aloCheck(maxWait = 100000): Promise<string> {
    const t0 = Date.now();
    const frames = () => [...document.querySelectorAll('iframe')];
    const ready = (f: HTMLIFrameElement) => !!f.contentDocument?.querySelector('.win, main, .root, .app') && !f.contentDocument.documentElement.classList.contains('booting');
    while (Date.now() - t0 < maxWait && frames().some((f) => !ready(f))) await new Promise((r) => setTimeout(r, 1000));
    await new Promise((r) => setTimeout(r, 800));
    const out: string[] = [];
    let n = 0;
    for (const f of frames()) {
      const d = f.contentDocument;
      if (!d || !ready(f)) { out.push(f.title + ' NOT LOADED'); continue; }
      n++;
      const W = Number(f.width), H = Number(f.height);
      for (const el of d.querySelectorAll<HTMLElement>('body *')) {
        const cs = d.defaultView!.getComputedStyle(el);
        if (cs.visibility === 'hidden' || cs.display === 'none') continue;
        if (el.closest('svg') && el.tagName.toLowerCase() !== 'svg') continue;
        if (el.closest('.page, .scroll, .stage')) continue; // scroll areas: checked below
        const r = el.getBoundingClientRect();
        if (!r.width || !r.height) continue;
        if (r.right > W + 1 || r.bottom > H + 1 || r.left < -1 || r.top < -1) { out.push(`${f.title} OUT ${el.tagName} ${[r.left, r.top, r.right, r.bottom].map(Math.round)}`); break; }
      }
      const pg = d.querySelector<HTMLElement>('.page.on');
      if (pg && pg.scrollWidth > pg.clientWidth + 1) out.push(`${f.title} SIDEWAYS SCROLL ${pg.scrollWidth} > ${pg.clientWidth}`);
      for (const el of d.querySelectorAll<HTMLElement>('.card, main, .stage, .vs, .who')) {
        if (d.defaultView!.getComputedStyle(el).visibility === 'hidden') continue;
        if (el.closest('.page:not(.on)')) continue;
        if (el.scrollHeight > el.clientHeight + 1 || el.scrollWidth > el.clientWidth + 1)
          out.push(`${f.title} OVERFLOW .${String(el.className).split(' ')[0]} ${el.scrollWidth}x${el.scrollHeight} > ${el.clientWidth}x${el.clientHeight}`);
      }
    }
    return `${n} loaded\n` + (out.join('\n') || 'all fit');
  }
  if (typeof window !== 'undefined') (window as unknown as { aloCheck: typeof aloCheck }).aloCheck = aloCheck;

  const toggle = <T,>(arr: T[], v: T) => (arr.includes(v) ? arr.filter((x) => x !== v) : [...arr, v]);
</script>

<div class="page">
  <header>
    <h1>Alo windows</h1>
    <div class="filters">
      {#each WINDOWS as w (w)}<button class:on={wins.includes(w)} onclick={() => (wins = toggle(wins, w))}>{w}</button>{/each}
      <span class="sep"></span>
      {#each ['en', 'zh'] as l (l)}<button class:on={langs.includes(l)} onclick={() => (langs = toggle(langs, l))}>{l}</button>{/each}
      <span class="sep"></span>
      {#each [14, 18, 22, 30, 40] as f (f)}<button class:on={sizes.includes(f)} onclick={() => (sizes = toggle(sizes, f).sort((a, b) => a - b))}>{f}</button>{/each}
      <input placeholder="fixture filter" bind:value={fxFilter} />
    </div>
    <div class="log">{#each log as l, i (i)}<div>{l}</div>{/each}</div>
  </header>

  {#each WINDOWS.filter((w) => wins.includes(w)) as w (w)}
    <section>
      <h2>/{w}</h2>
      {#each allFixtures[w].filter((f) => !fxFilter || f.includes(fxFilter)) as fx (fx)}
        <div class="fxrow">
          <h3>{fx}</h3>
          <div class="shots">
            {#each sizes as fs (fs)}
              {#each langs as lang (lang)}
                {@const sz = windowSize(w, fs)}
                {@const sc = SCALE[w] ?? 1}
                <figure>
                  <div class="frame" style:width="{sz.w * sc}px" style:height="{sz.h * sc}px">
                    <iframe
                      title="{w} {fx} {lang} {fs}"
                      src="/{w}?fx={encodeURIComponent(fx)}&lang={lang}&fs={fs}"
                      width={sz.w}
                      height={sz.h}
                      loading={eager ? "eager" : "lazy"}
                      style:transform="scale({sc})"
                    ></iframe>
                  </div>
                  <figcaption>{lang} · {fs} · {sz.w}×{sz.h}</figcaption>
                </figure>
              {/each}
            {/each}
          </div>
        </div>
      {/each}
    </section>
  {/each}
</div>

<style>
  .page { position: fixed; inset: 0; overflow: auto; background: #d8d0c4; padding: 24px 32px 80px; font-family: var(--fonts); user-select: text; }
  header { position: sticky; top: -24px; z-index: 5; background: #d8d0c4; padding: 8px 0 12px; margin: -8px 0 8px; }
  h1 { font-family: var(--display); font-size: 32px; margin: 0 0 8px; }
  h2 { font-family: var(--display); font-size: 26px; margin: 28px 0 6px; }
  h3 { font-size: 14px; font-weight: 700; color: var(--ink2); margin: 14px 0 6px; letter-spacing: 0.04em; }
  .filters { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  .filters button { border: 1px solid #bfb5a7; background: #ece6dd; border-radius: 999px; padding: 4px 12px; font-size: 14px; cursor: pointer; color: var(--ink2); }
  .filters button.on { background: var(--ink); color: var(--cream); border-color: var(--ink); }
  .filters input { margin-left: 8px; padding: 4px 10px; border-radius: 8px; border: 1px solid #bfb5a7; font-size: 14px; }
  .sep { width: 12px; }
  .log { font: 12px ui-monospace, monospace; color: var(--ink2); min-height: 16px; margin-top: 6px; }
  .shots { display: flex; flex-wrap: wrap; gap: 18px; align-items: flex-start; }
  figure { margin: 0; }
  .frame { position: relative; overflow: hidden; background-image: linear-gradient(45deg, #cfc6b9 25%, transparent 25%, transparent 75%, #cfc6b9 75%), linear-gradient(45deg, #cfc6b9 25%, transparent 25%, transparent 75%, #cfc6b9 75%); background-size: 24px 24px; background-position: 0 0, 12px 12px; outline: 1px dashed rgba(31, 26, 22, 0.25); }
  iframe { border: 0; position: absolute; left: 0; top: 0; transform-origin: 0 0; background: transparent; color-scheme: light; }
  figcaption { font-size: 12px; color: var(--ink2); margin-top: 4px; }
</style>
