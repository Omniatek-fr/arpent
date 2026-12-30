<script lang="ts">
  import { api } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';

  let { running }: { running: number } = $props();
  const t = $derived(i18n.t);
  const searching = $derived(app.running.some((j) => j.kind === 'duplicates'));
  /** Reading only, with the scan that a search waits for: there is no unfinished file. */
  const onlySearch = $derived(searching && app.running.every((j) => j.kind === 'duplicates' || j.kind === 'scan'));
  let leaving = $state(false);
  async function submit() {
    leaving = true;
    await app.attempt(() => api.quit());
    leaving = false;
  }
</script>

<Dialog title={t.quitTitle} onsubmit={submit} width={440}>
  <p>{onlySearch ? t.quitSearch : t.quitBody(running)}</p>
  {#if searching}<p>{t.quitSearchAgain}</p>{/if}
  {#snippet actions()}
    <button type="button" class="btn" data-first onclick={() => app.close()}>{t.quitStay}</button>
    <button class="btn danger" disabled={leaving}>{t.quitGo}</button>
  {/snippet}
</Dialog>
