<script lang="ts">
  import { api } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';

  let { running }: { running: number } = $props();
  const t = $derived(i18n.t);
  let leaving = $state(false);
  async function submit() {
    leaving = true;
    await app.attempt(() => api.quit());
    leaving = false;
  }
</script>

<Dialog title={t.quitTitle} onsubmit={submit} width={440}>
  <p>{t.quitBody(running)}</p>
  {#snippet actions()}
    <button type="button" class="btn" data-first onclick={() => app.close()}>{t.quitStay}</button>
    <button class="btn danger" disabled={leaving}>{t.quitGo}</button>
  {/snippet}
</Dialog>
