<script lang="ts">
  import type { AsideBatch } from '../../lib/api';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import { duplicates, fullPath } from '../../lib/state/duplicates.svelte';
  import Dialog from '../Dialog.svelte';

  let { batch }: { batch: AsideBatch } = $props();
  const t = $derived(i18n.t);
  const count = $derived(i18n.number(batch.files));

  function submit() {
    void duplicates.empty(batch);
    app.close();
  }
</script>

<Dialog title={t.dup.emptyTitle(count, batch.files === 1)} onsubmit={submit} width={480}>
  <p class="folder name">{fullPath({ location: batch.location, path: batch.folder })}</p>
  <p class="muted">{t.size}{t.colon}{i18n.bytes(batch.bytes)}</p>
  <p>{t.dup.emptyBody}</p>
  <p>{t.dup.emptyCheck}</p>
  {#snippet actions()}
    <button type="button" class="btn" data-first onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn danger">{t.dup.emptyGo}</button>
  {/snippet}
</Dialog>

<style>
  .folder { padding: 6px 10px; border: 1px solid var(--line); background: var(--raised); overflow-wrap: anywhere; }
</style>
