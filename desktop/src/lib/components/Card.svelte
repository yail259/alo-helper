<script lang="ts">
  // A card filling its transparent window, inside the shadow margin (ui.md §1.4). Fades in on show
  // and out on hide; the background drags the window.
  import type { Snippet } from 'svelte';
  import { dragWindow } from '../bridge';
  import { MARGIN } from '../sizes';

  let {
    visible = true,
    bg = 'var(--cream)',
    edge = 'var(--edge)',
    edgeW = 1,
    drag,
    pad = '36px 40px 40px',
    children,
  }: {
    visible?: boolean;
    bg?: string;
    edge?: string;
    edgeW?: number;
    drag?: 'face' | 'panel';
    pad?: string;
    children: Snippet;
  } = $props();

  function down(e: PointerEvent) {
    if (!drag || e.button !== 0) return;
    const el = e.target as HTMLElement;
    if (el.closest('button, input, textarea, a, [data-nodrag]')) return;
    void dragWindow(drag);
  }
</script>

<div class="win" style:padding="{MARGIN.top}px {MARGIN.right}px {MARGIN.bottom}px {MARGIN.left}px">
  <div
    class="card"
    class:shown={visible}
    class:drag={!!drag}
    role="presentation"
    onpointerdown={down}
    style:background={bg}
    style:padding={pad}
    style:--edge-c={edge}
    style:--edge-w="{edgeW}px"
  >
    {@render children()}
  </div>
</div>

<style>
  .win { position: fixed; inset: 0; display: flex; }
  .card {
    position: relative; flex: 1; min-width: 0; min-height: 0; border-radius: 20px;
    /* the edge is an inset ring, so its width can change without moving anything */
    box-shadow: inset 0 0 0 var(--edge-w) var(--edge-c), var(--shadow);
    display: flex; flex-direction: column;
    opacity: 0; transition: opacity 180ms var(--ease), background-color 200ms var(--ease), box-shadow 200ms var(--ease);
  }
  .card.shown { opacity: 1; }
  .card.drag { cursor: move; }
  .card :global(button) { cursor: pointer; }
</style>
