<script lang="ts">
  import { tick } from 'svelte';
  import { api } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { parentOf } from '../../lib/paths';
  import { explorer } from '../../lib/state/explorer.svelte';
  import { describe } from '../../lib/state/actions.svelte';
  import { app, type Item } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import Names from '../Names.svelte';

  let { items, permanent }: { items: Item[]; permanent: boolean } = $props();
  // The link switches to the permanent dialog, for the same items.
  let forever = $derived(permanent);
  let switchedAt = 0;
  const t = $derived(i18n.t);
  const count = $derived(i18n.number(items.length));
  const trash = $derived(!!app.location(items[0]!.target.location)?.trash);
  const size = $derived(items.every((i) => i.size !== null) ? items.reduce((a, i) => a + (i.size ?? 0), 0) : null);

  // Names can be the same in several folders: those that are not in the open one say where they are.
  const places = $derived(items.map((i) => (parentOf(i.target.path) === explorer.path ? null : parentOf(i.target.path) || '/')));

  async function switchToForever() {
    switchedAt = performance.now();
    forever = true;
    // The dialog stays open: the first focus goes to Cancel, as in a dialog that opens permanent.
    await tick();
    document.querySelector<HTMLElement>('dialog[open] [data-first]')?.focus();
  }
  function submit() {
    // A double click or a held key on the link ends here: the confirmation needs its own gesture.
    if (permanent !== forever && performance.now() - switchedAt < 700) return;
    void app.attempt(() => api.startDelete(items.map((i) => i.target), forever), describe(items));
    app.close();
  }
</script>

<Dialog title={(forever ? t.deleteForever : t.deleteTrash)(count, items.length === 1)} onsubmit={submit}>
  <Names names={items.map((i) => i.name)} places={places} />
  {#if size !== null}<p class="muted">{t.size}{t.colon}{i18n.bytes(size)}</p>{/if}
  <p>{!forever ? t.deleteTrashBody : trash ? t.deleteForeverBody : t.deleteShareBody}</p>
  {#if !forever}
    <p><button type="button" class="link" onclick={switchToForever}>{t.deleteForeverLink}</button> <span class="muted">{t.keyForever}</span></p>
  {/if}
  {#snippet actions()}
    <button type="button" class="btn" data-first={forever ? true : undefined} onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn {forever ? 'danger' : 'primary'}" data-first={forever ? undefined : true}>{forever ? t.deleteForeverGo : t.deleteTrashGo}</button>
  {/snippet}
</Dialog>
