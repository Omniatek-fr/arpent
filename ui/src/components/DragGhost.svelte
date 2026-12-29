<script lang="ts">
  import { i18n } from '../lib/i18n/index.svelte';
  import { describe, placeName } from '../lib/state/actions.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import Icon from './Icon.svelte';
  const t = $derived(i18n.t);
</script>

{#if drag.items}
  <div class={['ghost', { ok: drag.effect }]} role="status" style:transform="translate({Math.min(drag.x + 14, innerWidth - 340)}px, {Math.min(drag.y + 14, innerHeight - 40)}px)">
    {#if drag.effect && drag.destination}
      <Icon name={drag.effect === 'copy' ? 'copy' : 'forward'} />
      <span class="cut">{(drag.effect === 'copy' ? t.dropCopy : t.dropMove)(describe(drag.items), placeName(drag.destination))}</span>
    {:else}
      <span class="cut">{drag.destination ? t.dropNo : describe(drag.items)}</span>
    {/if}
  </div>
{/if}

<style>
  .ghost { position: fixed; left: 0; top: 0; z-index: 50; display: flex; align-items: center; gap: 8px; max-width: 330px; padding: 6px 10px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); box-shadow: var(--shadow); pointer-events: none; }
  .ok { border-color: var(--accent); }
  .ok :global(svg) { color: var(--accent); }
</style>
