<script lang="ts">
  import type { Space } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { isFull, usedRatio } from '../lib/space';

  let { space, off = false, thin = false }: { space: Space; off?: boolean; thin?: boolean } = $props();
  const ratio = $derived(usedRatio(space));
  const label = $derived(i18n.t.percentUsed(i18n.percent(ratio)));
</script>

<div class={['gauge', { thin, off, full: isFull(space) }]} role="img" aria-label={label}>
  <div class="fill" style:width="{ratio * 100}%"></div>
</div>

<style>
  /* A graduated scale: one line at each tenth, longer at the half. */
  .gauge { position: relative; height: 12px; border: 1px solid var(--line-2); background: var(--raised); }
  .gauge:not(.thin)::after {
    content: '';
    position: absolute;
    inset: auto -1px -6px;
    height: 5px;
    background:
      linear-gradient(var(--line-2) 0 0) 50% 0 / 1px 5px no-repeat,
      repeating-linear-gradient(90deg, var(--line-2) 0 1px, transparent 1px calc((100% - 1px) / 10)) 0 0 / 100% 3px no-repeat;
  }
  .thin { height: 4px; border: 0; background: var(--line); }
  .fill { height: 100%; background: var(--gauge); }
  .off .fill { background: var(--gauge-off); }
  .full .fill { background: repeating-linear-gradient(135deg, var(--full) 0 3px, color-mix(in srgb, var(--full) 45%, var(--raised)) 3px 5px); }
</style>
