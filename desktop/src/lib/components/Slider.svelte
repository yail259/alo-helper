<script lang="ts">
  // ui.md §15.3 slider: LINE groove with the filled part in INK, white handle. The mouse wheel does
  // nothing (Chromium range inputs ignore it), so scrolling the page never changes a value.
  let {
    value, min, max, step, fs = 22, oninput, onrelease, label = '',
  }: {
    value: number; min: number; max: number; step: number; fs?: number;
    oninput?: (v: number) => void; onrelease?: (v: number) => void; label?: string;
  } = $props();
  const p = $derived(((value - min) / (max - min)) * 100);
  const round = (v: number) => (Number.isInteger(step) ? Math.round(v) : Math.round(v * 100) / 100);
</script>

<input
  type="range"
  aria-label={label}
  {min}
  {max}
  {step}
  {value}
  style:--p="{p}%"
  style:--thumb="{fs + 4}px"
  style:height="{fs + 14}px"
  oninput={(e) => oninput?.(round(parseFloat((e.currentTarget as HTMLInputElement).value)))}
  onchange={(e) => onrelease?.(round(parseFloat((e.currentTarget as HTMLInputElement).value)))}
/>

<style>
  input {
    -webkit-appearance: none; appearance: none; width: 100%; background: transparent; margin: 0; cursor: pointer; display: block;
  }
  input::-webkit-slider-runnable-track {
    height: 6px; border-radius: 3px;
    background: linear-gradient(to right, var(--ink) 0 var(--p), var(--line) var(--p) 100%);
  }
  input::-webkit-slider-thumb {
    -webkit-appearance: none; appearance: none; width: var(--thumb); height: var(--thumb); border-radius: 50%;
    background: var(--white); border: 1px solid #d9cfc2; margin-top: calc(3px - var(--thumb) / 2);
    box-shadow: 0 1px 3px rgba(31, 26, 22, 0.18); transition: border-color 120ms;
  }
  input:hover::-webkit-slider-thumb, input:focus-visible::-webkit-slider-thumb { border-color: var(--ink3); }
  input:focus-visible { outline: none; }
</style>
