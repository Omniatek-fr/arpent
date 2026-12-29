<script lang="ts">
  import { api } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { hasTrash } from '../../lib/paths';
  import { describe } from '../../lib/state/actions.svelte';
  import { app, type Item } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import Names from '../Names.svelte';

  let { items, permanent }: { items: Item[]; permanent: boolean } = $props();
  const t = $derived(i18n.t);
  const count = $derived(i18n.number(items.length));
  const onShare = $derived(!hasTrash(app.location(items[0]!.target.location)));
  const size = $derived(items.every((i) => i.size !== null) ? items.reduce((a, i) => a + (i.size ?? 0), 0) : null);

  function submit() {
    void app.attempt(() => api.startDelete(items.map((i) => i.target), permanent), describe(items));
    app.close();
  }
</script>

<Dialog title={(permanent ? t.deleteForever : t.deleteTrash)(count, items.length === 1)} onsubmit={submit}>
  <Names names={items.map((i) => i.name)} />
  {#if size !== null}<p class="muted">{t.size}{t.colon}{i18n.bytes(size)}</p>{/if}
  <p>{!permanent ? t.deleteTrashBody : onShare ? t.deleteShareBody : t.deleteForeverBody}</p>
  {#snippet actions()}
    <button type="button" class="btn" data-first={permanent ? true : undefined} onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn {permanent ? 'danger' : 'primary'}" data-first={permanent ? undefined : true}>{permanent ? t.deleteForeverGo : t.deleteTrashGo}</button>
  {/snippet}
</Dialog>
