<script lang="ts">
  import type { ApiError } from '../../lib/api';
  import { api, toApiError } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import ErrorText from '../ErrorText.svelte';

  const t = $derived(i18n.t);
  // The answer may come after this dialog was closed, and another one opened.
  const mine = app.dialog;
  let address = $state('');
  let working = $state(false);
  let error = $state.raw<ApiError | null>(null);

  async function submit() {
    // People paste \\server\share or smb://server/share: only the machine is wanted.
    const host = address.trim().replace(/^smb:/i, '').replace(/^[\\/]+/, '').split(/[\\/]/)[0] ?? '';
    if (!host || working) return;
    working = true;
    error = null;
    try {
      const server = await api.addServer(host);
      void app.refreshSpaces();
      if (app.dialog !== mine) return;
      app.close();
      if (server.state === 'idle' && server.access === 'required') app.open({ kind: 'login', server });
    } catch (e) {
      error = toApiError(e);
    } finally {
      working = false;
    }
  }
</script>

<Dialog title={t.addServer} onsubmit={submit} width={400}>
  {#if error}<div role="alert"><ErrorText {error} /></div>{/if}
  <label>
    <span>{t.addServerLabel}</span>
    <input class="field" bind:value={address} data-first autocomplete="off" autocapitalize="off" spellcheck="false" />
    <small class="muted">{t.addServerHint}</small>
  </label>
  {#snippet actions()}
    <button type="button" class="btn" onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn primary" disabled={working || !address.trim()}>{t.add}</button>
  {/snippet}
</Dialog>

<style>
  label { display: grid; gap: 4px; }
  small { font-size: 12px; }
</style>
