<script lang="ts">
  // ui.md §15.3: 60 × 34, sage when on, knob slides in 140 ms. Disabled = 45 % opacity.
  let { checked = false, disabled = false, label = '', onchange }: { checked?: boolean; disabled?: boolean; label?: string; onchange?: (v: boolean) => void } = $props();
</script>

<button
  type="button"
  role="switch"
  class="sw"
  class:on={checked}
  aria-checked={checked}
  aria-label={label}
  {disabled}
  onclick={(e) => { e.stopPropagation(); if (!disabled) onchange?.(!checked); }}
>
  <span class="knob"></span>
</button>

<style>
  .sw {
    position: relative; flex: none; width: 60px; height: 34px; border: none; padding: 0; background: none; cursor: pointer; border-radius: 16px;
  }
  .sw::before {
    content: ''; position: absolute; left: 2px; top: 3px; width: 56px; height: 28px; border-radius: 14px; background: #ddd3c6;
    transition: background-color 140ms linear;
  }
  .sw.on::before { background: var(--sage); }
  .knob {
    position: absolute; left: 5px; top: 6px; width: 22px; height: 22px; border-radius: 50%; background: var(--white);
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.12), 0 1px 2px rgba(0, 0, 0, 0.12); transition: transform 140ms var(--ease);
  }
  .sw.on .knob { transform: translateX(28px); }
  .sw:disabled { opacity: 0.45; cursor: default; }
  .sw:focus-visible { outline: 2px solid var(--ink3); outline-offset: 0; }
</style>
