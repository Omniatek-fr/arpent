<script lang="ts">
  import type { JobKind, Skipped } from '../../lib/api';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import SkippedList from '../SkippedList.svelte';
  let { items, job }: { items: Skipped[]; job?: JobKind } = $props();
  const texts = $derived(job === 'setAside' || job === 'restoreAside' || job === 'emptyAside' ? i18n.t.dup.skipped[job] : {});
</script>

<Dialog title={i18n.t.skippedTitle} onsubmit={() => app.close()} width={520}>
  <SkippedList {items} {texts} />
  {#snippet actions()}<button class="btn primary" data-first>{i18n.t.close}</button>{/snippet}
</Dialog>
