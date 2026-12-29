<script lang="ts">
  import type { Server } from '../../lib/api';
  import { api } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { shown } from '../../lib/paths';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';

  let { server }: { server: Server } = $props();
  const t = $derived(i18n.t);
  function submit() {
    const { id, name } = server;
    const inside = app.view.screen === 'explorer' && app.serverOf(app.view.location)?.id === id;
    app.close();
    void app.attempt(async () => {
      await api.forgetServer(id);
      if (inside) app.replace({ screen: 'storage' });
      app.servers = app.servers.filter((s) => s.id !== id);
    }, name);
  }
</script>

<Dialog title={t.forgetTitle(shown(server.name))} onsubmit={submit} width={420}>
  <p>{t.forgetBody}</p>
  {#snippet actions()}
    <button type="button" class="btn" data-first onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn danger">{t.forgetGo}</button>
  {/snippet}
</Dialog>
