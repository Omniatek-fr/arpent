<script lang="ts">
  import type { Conflict, Target, TransferCheck } from '../../lib/api';
  import { api } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { describe, placeName } from '../../lib/state/actions.svelte';
  import { app, type Item } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import Icon from '../Icon.svelte';
  import Names from '../Names.svelte';

  let { operation, sources, destination, check, done }: {
    operation: 'copy' | 'move'; sources: Item[]; destination: Target; check: TransferCheck; done?: () => void;
  } = $props();
  const t = $derived(i18n.t);
  // A rename: the engine does not measure the folders.
  const inside = $derived(operation === 'move' && sources.every((s) => s.target.location === destination.location));
  let conflict = $state<Conflict>('keepBoth');
  const choices = $derived([
    { value: 'keepBoth', label: t.keepBoth, hint: t.keepBothHint },
    { value: 'skip', label: t.skip, hint: t.skipHint },
    { value: 'replace', label: t.replace, hint: t.replaceHint },
  ] as const);

  function submit() {
    const started = done;
    void app.attempt(async () => {
      await api.startTransfer(operation, sources.map((s) => s.target), destination, conflict);
      started?.();
    }, describe(sources));
    app.close();
  }
</script>

<Dialog title={(operation === 'copy' ? t.transferCopy : t.transferMove)(describe(sources), placeName(destination))} onsubmit={submit} width={500}>
  <p class="muted">{inside ? t.itemCount(i18n.number(sources.length), sources.length === 1) : t.transferSize(i18n.number(check.files), check.files === 1, i18n.bytes(check.bytes))}</p>
  {#if !check.fits}
    <div class="warn">
      <Icon name="warning" />
      <p><strong>{t.noFit(i18n.bytes(check.bytes), i18n.bytes(check.free))}</strong><br />{operation === 'move' ? t.noFitHintMove : t.noFitHint}</p>
    </div>
  {/if}
  {#if check.conflicts.length}
    <div class="conflict">
      <p>{t.conflictIntro(check.conflicts.length)}</p>
      <Names names={check.conflicts} limit={4} />
      <div role="radiogroup" aria-label={t.conflictIntro(check.conflicts.length)}>
        {#each choices as c (c.value)}
          <label>
            <input type="radio" name="conflict" value={c.value} bind:group={conflict} data-first={c.value === 'keepBoth' ? true : undefined} />
            <span>{c.label}<small>{c.hint}</small></span>
          </label>
        {/each}
      </div>
    </div>
  {/if}
  {#snippet actions()}
    <button type="button" class="btn" data-first={check.conflicts.length ? undefined : true} onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn primary">{!check.fits ? t.startAnyway : operation === 'copy' ? t.copy : t.move}</button>
  {/snippet}
</Dialog>

<style>
  .conflict { display: grid; gap: 8px; }
  [role='radiogroup'] { display: grid; gap: 8px; margin-top: 4px; }
  label { display: flex; gap: 8px; align-items: flex-start; }
  label input { margin: 2px 0 0; accent-color: var(--accent); }
  small { display: block; font-size: 12px; color: var(--ink-2); }
  .warn { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--full); }
  .warn :global(svg) { margin-top: 1px; color: var(--full-ink); }
</style>
