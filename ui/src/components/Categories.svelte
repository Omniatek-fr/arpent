<script lang="ts">
  import type { Category } from '../lib/api';
  import { api } from '../lib/backend';
  import { i18n } from '../lib/i18n/index.svelte';
  import { app } from '../lib/state/app.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import { Follow } from '../lib/state/follow.svelte';
  import ScanGap from './ScanGap.svelte';

  let { onpick }: { onpick: (category: Category) => void } = $props();
  const t = $derived(i18n.t);
  const follow = new Follow(async (target) => (await api.categories(target)).filter((c) => c.files > 0).sort((a, b) => b.bytes - a.bytes));
  const answer = $derived(follow.answer?.target.location === explorer.location ? follow.answer : null);
  const stats = $derived(answer?.value ?? null);
  const error = $derived(answer?.error);

  $effect(() => {
    void explorer.version;
    void app.scans[explorer.location];
    follow.ask({ location: explorer.location, path: explorer.viewed });
  });
  const total = $derived(stats?.reduce((a, c) => a + c.bytes, 0) || 1);
  const most = $derived(stats?.[0]?.bytes || 1);
</script>

{#if error}<ScanGap {error} />
{:else if stats && !stats.length}<p class="muted empty">{t.scanEmpty}</p>
{:else if stats}
  <ul>
    {#each stats as c (c.category)}
      <li>
        <button onclick={() => onpick(c.category)}>
          <span class="label">{t.categories[c.category]}</span>
          <span class="size">{i18n.bytes(c.bytes)}</span>
          <span class="part">{i18n.percent(c.bytes / total)}</span>
          <span class="track"><span style:width="{(100 * c.bytes) / most}%" style:background="var(--cat-{c.category})"></span></span>
          <span class="count">{t.fileCount(i18n.number(c.files), c.files === 1)}</span>
        </button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul { height: 100%; overflow: auto; padding: 6px 0; }
  button { display: grid; grid-template-columns: minmax(0, 1fr) auto 92px; gap: 4px 10px; align-items: baseline; width: 100%; padding: 8px 14px; border: 0; background: none; text-align: left; }
  button:hover { background: var(--hover); }
  button:focus-visible { outline-offset: -2px; }
  .size { font-weight: 600; }
  .part { text-align: right; color: var(--ink-2); }
  .track { grid-column: 1 / 3; align-self: center; height: 12px; }
  .track span { display: block; height: 100%; min-width: 2px; border-radius: 0 2px 2px 0; box-shadow: inset 0 0 0 1px var(--key-edge); }
  .count { text-align: right; color: var(--ink-2); font-size: 12px; white-space: nowrap; grid-column: 3; justify-self: end; }
  .empty { padding: 24px 18px; }
</style>
