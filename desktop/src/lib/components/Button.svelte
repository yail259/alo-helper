<script lang="ts">
  // ui.md §1.5. Height size×2.5, pill radius; soft = words only, quiet = paper pill, main = ink.
  import type { Snippet } from 'svelte';
  let {
    kind = 'soft',
    size = 22,
    disabled = false,
    hidden = false,
    focusable = true,
    onclick,
    children,
    title,
    width,
  }: {
    kind?: 'main' | 'soft' | 'quiet' | 'care' | 'amber';
    size?: number;
    disabled?: boolean;
    /** keep its place but invisible (buttons never move) */
    hidden?: boolean;
    /** false: never takes keyboard focus (scam cover) */
    focusable?: boolean;
    onclick?: (e: MouseEvent) => void;
    children: Snippet;
    title?: string;
    width?: number;
  } = $props();
  const h = $derived(Math.round(size * 2.5));
  const pad = $derived(kind === 'soft' ? 14 : Math.round(size * 1.4));
</script>

<button
  type="button"
  class="btn {kind}"
  class:hidden
  {disabled}
  {title}
  tabindex={focusable && !hidden ? 0 : -1}
  aria-hidden={hidden}
  onmousedown={(e) => { if (!focusable) e.preventDefault(); }}
  onclick={(e) => { if (!hidden && !disabled) onclick?.(e); }}
  style:height="{h}px"
  style:min-width={width ? `${width}px` : undefined}
  style:padding="0 {pad}px"
  style:font-size="{size}px"
  style:border-radius="{h / 2}px"
>
  {@render children()}
</button>

<style>
  .btn {
    flex: none; border: none; display: inline-flex; align-items: center; justify-content: center; gap: 0.4em;
    white-space: nowrap; cursor: pointer; line-height: 1; font-weight: 700;
    transition: background-color 120ms var(--ease), color 120ms var(--ease), opacity 160ms var(--ease);
  }
  .btn:active:not(:disabled) { transform: translateY(0.5px); }
  .main { background: var(--ink); color: var(--cream); }
  .main:hover { background: var(--main-hover); }
  .soft { background: transparent; color: var(--ink2); font-weight: 400; }
  .soft:hover { background: var(--paper2); color: var(--ink); }
  .quiet { background: var(--paper2); color: var(--ink); }
  .quiet:hover { background: var(--quiet-hover); }
  .care { background: var(--care); color: #fff; }
  .care:hover { background: var(--care-hover); }
  .amber { background: var(--amber); color: var(--ink); }
  .amber:hover { background: var(--amber-down); }
  .btn:disabled { background: transparent; color: rgba(31, 26, 22, 0.32); cursor: default; }
  .quiet:disabled, .main:disabled { background: var(--paper); }
  .hidden { visibility: hidden; pointer-events: none; }
</style>
