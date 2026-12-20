<script lang="ts">
  const windows = ['face', 'panel', 'pill', 'cover', 'settings', 'tour', 'pointers', 'waiting'];
  $effect(() => { document.documentElement.classList.remove('booting'); });
</script>

<main>
  <h1 class="t-title">Alo windows</h1>
  <p><a href="/gallery">Gallery: every window, every state</a></p>
  <ul>{#each windows as w (w)}<li><a href="/{w}">/{w}</a></li>{/each}</ul>
</main>

<style>
  main { padding: 40px; font-size: 20px; background: var(--paper); min-height: 100vh; overflow: auto; }
  a { color: var(--ink); }
</style>
