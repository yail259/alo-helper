<script lang="ts">
  // ui.md §15.3 dropdown, drawn by us (a native popup can't be styled): PAPER box, chevron, white list.
  // Opens below (or above when there's no room), closes on outside click, scroll, Esc.
  import { tick } from 'svelte';
  let {
    value, options, fs = 22, onchange, label = '', disabled = false, maxWidth,
  }: {
    value: string; options: { value: string; label: string }[]; fs?: number; onchange?: (v: string) => void;
    label?: string; disabled?: boolean; maxWidth?: number;
  } = $props();

  let open = $state(false);
  let btn: HTMLButtonElement | undefined = $state();
  let list: HTMLDivElement | undefined = $state();
  let pos = $state({ left: 0, top: 0, width: 0, maxH: 300, up: false });
  let active = $state(0);
  const current = $derived(options.find((o) => o.value === value) ?? options[0]);

  async function show() {
    if (disabled || !btn) return;
    const r = btn.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - 12;
    const above = r.top - 12;
    const want = Math.min(options.length * Math.round(fs * 2.1) + 14, 420);
    const up = below < want && above > below;
    pos = { left: r.left, top: up ? r.top - 6 : r.bottom + 6, width: r.width, maxH: Math.max(120, Math.min(want, up ? above : below)), up };
    active = Math.max(0, options.findIndex((o) => o.value === value));
    open = true;
    await tick();
    if (list) {
      const lw = list.getBoundingClientRect().width;
      if (pos.left + lw > window.innerWidth - 12) pos.left = Math.max(12, r.right - lw);
    }
    list?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
    list?.focus();
  }
  function choose(v: string) {
    open = false;
    btn?.focus();
    if (v !== value) onchange?.(v);
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); open = false; btn?.focus(); }
    else if (e.key === 'ArrowDown') { e.preventDefault(); active = Math.min(options.length - 1, active + 1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); active = Math.max(0, active - 1); }
    else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); choose(options[active].value); }
  }
  $effect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e.type === 'scroll' && list && list.contains(e.target as Node)) return;
      if (e.type === 'pointerdown' && (list?.contains(e.target as Node) || btn?.contains(e.target as Node))) return;
      open = false;
    };
    window.addEventListener('pointerdown', close, true);
    window.addEventListener('scroll', close, true);
    window.addEventListener('resize', close);
    return () => {
      window.removeEventListener('pointerdown', close, true);
      window.removeEventListener('scroll', close, true);
      window.removeEventListener('resize', close);
    };
  });
</script>

<button
  bind:this={btn}
  type="button"
  class="sel"
  class:open
  {disabled}
  aria-haspopup="listbox"
  aria-expanded={open}
  aria-label={label}
  onclick={() => (open ? (open = false) : show())}
  onkeydown={(e) => { if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); void show(); } }}
  style:font-size="{fs}px"
  style:min-height="{Math.round(fs * 2.1)}px"
  style:max-width={maxWidth ? `${maxWidth}px` : `${fs * 22}px`}
>
  <span class="cur">{current?.label ?? ''}</span>
  <svg class="chev" viewBox="0 0 32 32" width="18" height="18" aria-hidden="true"><polyline points="8,12 16,20 24,12" fill="none" stroke="var(--ink2)" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
</button>

{#if open}
  <div
    bind:this={list}
    class="list"
    class:up={pos.up}
    role="listbox"
    tabindex="-1"
    onkeydown={key}
    style:left="{pos.left}px"
    style:top="{pos.top}px"
    style:min-width="{pos.width}px"
    style:max-height="{pos.maxH}px"
    style:font-size="{fs}px"
  >
    {#each options as o, i (o.value)}
      <div
        class="opt"
        class:sel-opt={o.value === value}
        class:active={i === active}
        role="option"
        tabindex="-1"
        aria-selected={o.value === value}
        onpointerenter={() => (active = i)}
        onclick={() => choose(o.value)}
        onkeydown={() => {}}
        style:min-height="{Math.round(fs * 2.1)}px"
      >{o.label}</div>
    {/each}
  </div>
{/if}

<style>
  .sel {
    display: inline-flex; align-items: center; gap: 10px; min-width: 0; padding: 6px 12px 6px 16px; border: 1px solid var(--line);
    border-radius: 12px; background: var(--paper); color: var(--ink); cursor: pointer; text-align: left; line-height: 1.25;
    transition: border-color 120ms, background-color 120ms;
  }
  .sel:hover { border-color: #ddd0bf; }
  .sel.open, .sel:focus-visible { border-color: var(--ink3); outline: none; }
  .sel:disabled { opacity: 0.45; cursor: default; }
  .cur { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chev { flex: none; transition: transform 160ms var(--ease); }
  .open .chev { transform: rotate(180deg); }
  .list {
    position: fixed; z-index: 100; background: var(--white); border: 1px solid var(--line); border-radius: 10px; padding: 6px;
    overflow-y: auto; box-shadow: 0 10px 30px rgba(31, 26, 22, 0.14); animation: drop 140ms var(--ease);
    max-width: calc(100vw - 24px); outline: none;
  }
  .list.up { transform: translateY(-100%); animation-name: dropup; }
  @keyframes drop { from { opacity: 0; } to { opacity: 1; } }
  @keyframes dropup { from { opacity: 0; } to { opacity: 1; } }
  .opt { display: flex; align-items: center; padding: 2px 12px; border-radius: 8px; cursor: pointer; color: var(--body); line-height: 1.25; }
  .opt.active { background: var(--paper); }
  .opt.sel-opt { background: var(--paper2); color: var(--ink); font-weight: 700; }
</style>
