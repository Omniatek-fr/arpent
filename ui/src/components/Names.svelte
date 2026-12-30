<script lang="ts">
  // A few names, then how many more: enough to recognise what is concerned.
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  /** `places`: the folder of each item, for those that are not in the open one. */
  let { names, places = [], limit = 6 }: { names: string[]; places?: (string | null)[]; limit?: number } = $props();
  const rest = $derived(names.length - limit);
</script>

<ul>
  {#each names.slice(0, rest === 1 ? limit + 1 : limit) as name, i (i)}<li class={{ cut: !places[i] }} title={shown(places[i] ? `${places[i]}/${name}` : name)}><span class="name">{shown(name)}</span>{#if places[i]}<small class="cut muted">{shown(places[i])}</small>{/if}</li>{/each}
  {#if rest > 1}<li class="muted">{i18n.t.others(i18n.number(rest), false)}</li>{/if}
</ul>

<style>
  ul { padding: 6px 10px; border: 1px solid var(--line); background: var(--raised); }
  li { line-height: 22px; }
  .name { overflow-wrap: anywhere; }
  .cut .name { overflow-wrap: normal; }
  small { display: block; margin-top: -4px; padding-bottom: 3px; font-size: 12px; line-height: 18px; }
</style>
