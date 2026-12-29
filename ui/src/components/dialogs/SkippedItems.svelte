<script lang="ts">
  import type { Skipped } from '../../lib/api';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import SkippedList from '../SkippedList.svelte';
  let { items }: { items: Skipped[] } = $props();
</script>

<Dialog title={i18n.t.skippedTitle} onsubmit={() => app.close()} width={520}>
  <SkippedList {items} />
  {#snippet actions()}<button class="btn primary" data-first>{i18n.t.close}</button>{/snippet}
</Dialog>
