<script lang="ts">
  // The whole storage as one plan: each disk is as wide as its capacity and filled to
  // its used part, so equal surfaces are equal amounts of data.
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { disks, isFull, usedRatio } from '../lib/space';
  import { openLocation } from '../lib/state/actions.svelte';

  let { items }: { items: ReturnType<typeof disks> } = $props();
  let width = $state(0);
  const total = $derived(items.reduce((a, d) => a + d.space.total, 0));
  const names = (d: (typeof items)[number]) => d.places.map((p) => shown(p.label)).join(' + ');
</script>

<div class="strip" bind:clientWidth={width}>
  {#each items as d (d.places[0]!.id)}
    {const ratio = $derived(usedRatio(d.space))}
    {const room = $derived((width * d.space.total) / total)}
    <button
      style:flex-grow={d.space.total} class={{ full: isFull(d.space) }}
      title="{names(d)}: {i18n.percent(ratio)}, {i18n.t.freeOf(i18n.bytes(d.space.free), i18n.bytes(d.space.total))}"
      aria-label="{names(d)}: {i18n.percent(ratio)}, {i18n.t.freeOf(i18n.bytes(d.space.free), i18n.bytes(d.space.total))}"
      onclick={() => openLocation(d.places[0]!.id)}
    >
      <span class="fill" style:height="{ratio * 100}%"></span>
      {#if room > 96}<span class="label"><span class="cut name">{names(d)}</span><span>{i18n.percent(ratio)}</span></span>{/if}
    </button>
  {/each}
</div>

<style>
  .strip { display: flex; gap: 2px; height: 104px; padding-left: 9px; position: relative; }
  /* Graduated at each quarter. */
  .strip::before {
    content: '';
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 6px;
    border-right: 1px solid var(--line-2);
    background: repeating-linear-gradient(var(--line-2) 0 1px, transparent 1px calc((100% - 1px) / 4));
  }
  button { position: relative; flex: 1 1 0; min-width: 8px; padding: 0; border: 1px solid var(--line-2); background: var(--raised); overflow: hidden; text-align: left; }
  button:hover { border-color: var(--ink); }
  .fill { position: absolute; inset: auto 0 0; background: var(--gauge); }
  .full .fill { border-top: 2px solid var(--full); background: repeating-linear-gradient(135deg, var(--full) 0 1px, color-mix(in srgb, var(--full) 22%, var(--raised)) 1px 6px); }
  .label { position: absolute; left: 6px; bottom: 6px; max-width: calc(100% - 12px); display: flex; gap: 8px; padding: 2px 7px; background: var(--surface); font-size: 12px; }
  .label span:last-child { font-weight: 600; }
</style>
