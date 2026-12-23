<script lang="ts">
  // The answer bubble beside Alo (ui.md §5), plus the confirm (§7) and scam warning (§8) cards, all in
  // ONE fixed-size window (§21 #2): long answers scroll inside, the spoken sentence is highlighted
  // and kept in view, and switching between answer / confirm / warning cross-fades.
  import { onMount, tick } from 'svelte';
  import AloFace from '$lib/components/AloFace.svelte';
  import Button from '$lib/components/Button.svelte';
  import Card from '$lib/components/Card.svelte';
  import { call, connect } from '$lib/bridge';
  import { panelFixture } from '$lib/fixtures';
  import { panelGeom, cardFace } from '$lib/sizes';
  import { t } from '$lib/words';
  import type { PanelState } from '$lib/types';

  let s: PanelState = $state(panelFixture('answer', 'en', 22));
  const fs = $derived(s.fontSize);
  const g = $derived(panelGeom(fs));
  const view = $derived(s.warning ? 'warning' : s.confirm ? 'confirm' : 'answer');

  // keep the last confirm/warning content while it fades out
  let lastConfirm: NonNullable<PanelState['confirm']> = $state({ description: '', allowVoice: false });
  let lastWarning = $state({ title: '', text: '' });
  $effect(() => { if (s.confirm) lastConfirm = s.confirm; });
  $effect(() => { if (s.warning) lastWarning = s.warning; });

  // ---- answer text: lead sentence + spoken-sentence highlight ----
  type Seg = { text: string; lead: boolean; hl: boolean };
  function segments(raw: string, highlight: string): Seg[] {
    let text = raw;
    let leadEnd = 0;
    const m = /[.!?。！？](?=\s|$)|[。！？]/.exec(text);
    if (m && m.index < 90 && text.slice(m.index + 1).trim()) {
      leadEnd = m.index + 1;
      let rest = text.slice(leadEnd);
      if (rest.startsWith(' ')) rest = rest.slice(1);
      if (!rest.startsWith('\n')) rest = '\n' + rest;
      text = text.slice(0, leadEnd) + rest;
    }
    let hs = -1;
    let he = -1;
    if (highlight) {
      hs = text.indexOf(highlight);
      if (hs >= 0) he = hs + highlight.length;
    }
    const cuts = [...new Set([0, leadEnd, hs, he, text.length].filter((n) => n >= 0 && n <= text.length))].sort((a, b) => a - b);
    const out: Seg[] = [];
    for (let i = 0; i < cuts.length - 1; i++) {
      const a = cuts[i];
      const b = cuts[i + 1];
      if (b > a) out.push({ text: text.slice(a, b), lead: a < leadEnd, hl: hs >= 0 && a >= hs && b <= he });
    }
    return out;
  }
  const segs = $derived(segments(s.text || '', s.highlight || ''));

  let scroller: HTMLDivElement | undefined = $state();
  let more = $state(false);
  function measureMore() {
    if (!scroller) return;
    more = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight > 2;
  }
  $effect(() => {
    void segs;
    void tick().then(() => {
      measureMore();
      const hl = scroller?.querySelector('.hl');
      hl?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    });
  });

  // ---- typing row ----
  let localTyping = $state(false);
  const typingOpen = $derived(s.typing || localTyping);
  let draft = $state('');
  let input: HTMLInputElement | undefined = $state();
  $effect(() => { if (!s.visible) { localTyping = false; } });

  async function openTyping(prefill?: string) {
    if (!localTyping && !s.typing) void call('open_typing');
    localTyping = true;
    if (prefill !== undefined) draft = prefill;
    await tick();
    input?.focus();
    if (prefill !== undefined) input?.select();
  }
  function submit() {
    const text = draft.trim();
    if (!text) return;
    draft = '';
    void call('ask_text', { text });
  }
  function fixHeard() {
    void openTyping(s.heard.replace(/^[…\s.]+/, ''));
  }
  function close() {
    localTyping = false;
    void call('panel_close');
  }

  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    if (view === 'confirm') void call('confirm_answer', { yes: false });
    else if (view === 'warning') void call('warning_ack');
    else close();
  }

  onMount(() => {
    let off: (() => void) | undefined;
    void connect<PanelState>('panel', (n) => (s = n)).then((f) => (off = f));
    return () => off?.();
  });

  const bg = $derived(view === 'warning' ? 'var(--care-bg)' : 'var(--cream)');
  const edge = $derived(view === 'warning' ? 'var(--care)' : view === 'confirm' ? 'var(--amber)' : 'var(--edge)');
  const edgeW = $derived(view === 'warning' ? 3 : view === 'confirm' ? 2 : 1);
  const xSize = $derived(Math.round(fs * 1.7));
</script>

<svelte:window onkeydown={onKey} />

<div lang={s.lang} style:--fs="{fs}px" class="root">
  <Card visible={s.visible} drag="panel" {bg} {edge} {edgeW} pad="0">
    <div class="stack views">
      <!-- ANSWER -->
      <section class="view answer" class:on={view === 'answer'} style:padding="20px 22px 18px 28px" style:gap="10px">
        <div class="top">
          <div class="who" style:min-height="{Math.round(fs * 1.45)}px">
            {#if s.status}<p class="status" style:font-size="{fs}px">{s.status}</p>{/if}
            {#if s.heard}
              <button class="heard" style:font-size="{fs}px" onclick={fixHeard} data-nodrag>
                {t('you_said', s.lang, { q: s.heard })}<span class="pen" aria-hidden="true"> ✎</span>
              </button>
            {/if}
          </div>
          <button class="x" aria-label={t('close', s.lang)} onclick={close} style:width="{xSize}px" style:height="{xSize}px">
            <svg viewBox="0 0 20 20" width={Math.round(fs * 0.62)} height={Math.round(fs * 0.62)} aria-hidden="true"><path d="M4 4l12 12M16 4L4 16" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" /></svg>
          </button>
        </div>

        <div class="scroll" class:more bind:this={scroller} onscroll={measureMore} style:padding-right="10px">
          <p class="text" style:font-size="{fs + 1}px" style:max-width="{g.textW}px">
            {#each segs as seg, i (i)}<span class:lead={seg.lead} class:hl={seg.hl} style:font-size={seg.lead ? `${fs + 7}px` : undefined}>{seg.text}</span>{/each}
          </p>
        </div>

        {#if typingOpen}
          <div class="typing" style:gap="8px">
            <input
              bind:this={input}
              bind:value={draft}
              placeholder={t('type_here', s.lang)}
              onkeydown={(e) => { if (e.key === 'Enter') submit(); }}
              style:height="{Math.round(fs * 2.5)}px"
              style:border-radius="{Math.round(fs * 1.25)}px"
              style:font-size="{fs}px"
              data-nodrag
            />
            <Button kind="main" size={fs} onclick={submit}>{t('ask', s.lang)}</Button>
          </div>
        {/if}

        <div class="rule"></div>
        <div class="actions">
          <Button kind="soft" size={fs} onclick={() => openTyping()}>{t('ask_another', s.lang)}</Button>
          <Button kind="soft" size={fs} hidden={!s.canRepeat} onclick={() => call('repeat')}>{t('again', s.lang)}</Button>
          <span class="grow"></span>
          <Button kind="quiet" size={fs} onclick={() => call('call_helper')}>{t('call', s.lang, { helper: s.helper })}</Button>
        </div>
      </section>

      <!-- CONFIRM -->
      <section class="view card-view" class:on={view === 'confirm'}>
        <header class="head">
          <AloFace face="talking" size={cardFace(fs)} />
          <h2 class="t-headline" style:font-size="{Math.floor(fs * 1.45)}px">{lastConfirm.title ?? t('shall_i_title', s.lang)}</h2>
        </header>
        <div class="scroll grow-y"><p class="t-body pre" style:font-size="{fs}px">{lastConfirm.description}</p></div>
        <div class="actions">
          <Button kind="soft" size={fs} onclick={() => call('confirm_answer', { yes: false })}>{t('no', s.lang)}</Button>
          <span class="grow"></span>
          <Button kind="main" size={fs} onclick={() => call('confirm_answer', { yes: true })}>{lastConfirm.yes ?? t('yes', s.lang)}</Button>
        </div>
      </section>

      <!-- SCAM WARNING -->
      <section class="view card-view" class:on={view === 'warning'}>
        <header class="head">
          <AloFace face="worried" size={cardFace(fs)} />
          <h2 class="t-headline care" style:font-size="{Math.floor(fs * 1.45)}px">{lastWarning.title}</h2>
        </header>
        <div class="scroll grow-y"><p class="t-body pre" style:font-size="{fs}px">{lastWarning.text}</p></div>
        <div class="actions">
          <span class="grow"></span>
          <Button kind="care" size={fs} onclick={() => call('warning_ack')}>{t('ok_understand', s.lang)}</Button>
        </div>
      </section>
    </div>
  </Card>
</div>

<style>
  .root { position: fixed; inset: 0; }
  .views { flex: 1; min-height: 0; grid-template: minmax(0, 1fr) / minmax(0, 1fr); }
  .view { display: flex; flex-direction: column; min-height: 0; min-width: 0; }
  .top { display: flex; align-items: flex-start; gap: 8px; }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; justify-content: center; gap: 2px; }
  .status { color: var(--ink2); line-height: 1.4; font-family: var(--fonts); }
  .heard {
    all: unset; cursor: pointer; color: var(--ink2); line-height: 1.4; font-family: var(--fonts);
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
    border-radius: 6px; transition: color 120ms;
  }
  .heard:hover { color: var(--ink); }
  .pen { color: var(--ink3); }
  .x {
    flex: none; border: none; border-radius: 50%; background: transparent; color: var(--ink2);
    display: flex; align-items: center; justify-content: center; margin: -4px -6px 0 0;
    transition: background-color 120ms, color 120ms;
  }
  .x:hover { background: var(--paper2); color: var(--ink); }
  .scroll { flex: 1; min-height: 0; overflow-y: auto; overflow-x: hidden; }
  .scroll.more { mask-image: linear-gradient(to bottom, #000 calc(100% - 28px), transparent); }
  .text { font-family: var(--fonts); color: var(--body); line-height: 1.5; white-space: pre-line; overflow-wrap: anywhere; }
  .text .lead { font-family: var(--display); color: var(--ink); line-height: 1.3; }
  .text .hl { background: var(--paper2); border-radius: 4px; box-shadow: 0 0 0 3px var(--paper2); transition: background-color 200ms; }
  .typing { display: flex; align-items: center; animation: rise 180ms var(--ease); }
  @keyframes rise { from { opacity: 0; } to { opacity: 1; } }
  input {
    flex: 1; min-width: 0; padding: 0 16px; border: 2px solid var(--paper); background: var(--paper); color: var(--ink);
    font-family: var(--fonts); transition: border-color 120ms, background-color 120ms;
  }
  input::placeholder { color: var(--ink3); }
  input:focus { border-color: var(--line); background: var(--white); outline: none; }
  .rule { height: 1px; background: var(--line); flex: none; margin-top: 2px; }
  .actions { display: flex; align-items: center; gap: 4px; flex: none; }
  .grow { flex: 1; }
  .card-view { padding: 36px 40px 40px; gap: 16px; }
  .head { display: flex; align-items: center; gap: 16px; }
  .head h2 { flex: 1; min-width: 0; }
  .care { color: var(--care); }
  .grow-y { flex: 1; }
  .pre { white-space: pre-line; }
</style>
