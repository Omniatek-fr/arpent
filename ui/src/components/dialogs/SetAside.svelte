<script lang="ts">
  import type { SetAsidePlan, SetAsideRequest } from '../../lib/api';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import { ASIDE_FOLDER, duplicates } from '../../lib/state/duplicates.svelte';
  import Dialog from '../Dialog.svelte';
  import Icon from '../Icon.svelte';

  let { request, plan, keep }: { request: SetAsideRequest; plan: SetAsidePlan; keep: string | null } = $props();
  const t = $derived(i18n.t);
  const count = $derived(i18n.number(plan.files));

  function submit() {
    if (plan.files) void duplicates.setAside(request);
    app.close();
  }
</script>

<Dialog title={plan.files ? t.dup.askTitle(count, plan.files === 1) : t.dup.askNone} onsubmit={submit} width={500}>
  {#if plan.files}<p><strong>{t.dup.askSize(count, plan.files === 1, i18n.bytes(plan.bytes))}</strong></p>{/if}
  {#if keep}<p class="keep">{t.dup.askKeep}{t.colon}<span class="name">{keep}</span></p>{/if}
  {#if plan.kept}<p>{t.dup.askKept(i18n.number(plan.kept), plan.kept === 1)}</p>{/if}
  {#if plan.files}
    {#if plan.program}<div class="warn"><Icon name="warning" /><p><strong>{t.dup.askProgram}</strong><br />{t.dup.askProgramMore}</p></div>{/if}
    {#if plan.acrossDisks}<div class="warn"><Icon name="warning" /><p><strong>{t.dup.askAcross}</strong><br />{t.dup.askAcrossMore}</p></div>{/if}
    <p>{t.dup.askExplain(ASIDE_FOLDER)}</p>
  {/if}
  {#snippet actions()}
    {#if plan.files}
      <button type="button" class="btn" data-first onclick={() => app.close()}>{t.cancel}</button>
      <button class="btn primary">{t.dup.askGo}</button>
    {:else}<button class="btn primary" data-first>{t.close}</button>{/if}
  {/snippet}
</Dialog>

<style>
  .keep { overflow-wrap: anywhere; }
  .warn { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--full); }
  .warn :global(svg) { margin-top: 1px; color: var(--full-ink); }
</style>
