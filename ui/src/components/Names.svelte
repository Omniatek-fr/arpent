<script lang="ts">
  // A few names, then how many more: enough to recognise what is concerned.
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  let { names, limit = 6 }: { names: string[]; limit?: number } = $props();
  const rest = $derived(names.length - limit);
</script>

<ul>
  {#each names.slice(0, rest === 1 ? limit + 1 : limit) as name, i (i)}<li class="cut name" title={shown(name)}>{shown(name)}</li>{/each}
  {#if rest > 1}<li class="muted">{i18n.t.others(i18n.number(rest), false)}</li>{/if}
</ul>

<style>
  ul { padding: 6px 10px; border: 1px solid var(--line); background: var(--raised); }
  li { line-height: 22px; }
</style>
