<script lang="ts">
  import { untrack } from 'svelte';
  import type { ApiError, ArchiveFormat, ArchivePlan } from '../../lib/api';
  import { api, toApiError } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { shown } from '../../lib/paths';
  import { app, type Item } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import ErrorText from '../ErrorText.svelte';
  import Icon from '../Icon.svelte';

  let { item }: { item: Item } = $props();
  const t = $derived(i18n.t);
  // The answer may come after this dialog was closed, and another one opened.
  const mine = app.dialog;
  const EXTENSION: Record<ArchiveFormat, string> = { zip: '.zip', sevenZ: '.7z' };
  const bare = (name: string) => name.trim().replace(/\.(zip|7z)$/i, '');

  let plan = $state.raw<ArchivePlan | null>(null);
  let error = $state.raw<ApiError | null>(null);
  let name = $state(untrack(() => item.name));
  let touched = false;
  let format = $state<ArchiveFormat>('zip');
  let working = $state(false);
  let blocked = $state(false);

  api.planArchive(untrack(() => item.target)).then(
    (p) => {
      plan = p;
      if (!touched && p.suggestedName) name = bare(p.suggestedName);
    },
    (e) => {
      error = toApiError(e);
      blocked = true;
    },
  );

  // Text, tables, raw images and similar usually lose 30 to 70 % of their size; files
  // that are already compressed lose nothing.
  const gain = $derived.by(() => {
    if (!plan) return null;
    if (!plan.bytes) return t.gainNone;
    if (plan.alreadyCompressed > 0.7) return t.gainSmall(i18n.percent(plan.alreadyCompressed));
    const open = plan.bytes * (1 - plan.alreadyCompressed);
    return t.gainRange(i18n.bytes(open * 0.3), i18n.bytes(open * 0.7));
  });

  async function submit() {
    if (!plan || working || !bare(name)) return;
    working = true;
    error = null;
    try {
      await api.startArchive(item.target, bare(name) + EXTENSION[format], format);
      if (app.dialog === mine) app.close();
    } catch (e) {
      error = toApiError(e);
      working = false;
    }
  }
</script>

<Dialog title={t.compressTitle(shown(item.name))} onsubmit={submit} width={500}>
  {#if error}<div role="alert"><ErrorText {error} /></div>{/if}
  <dl aria-busy={!plan && !error}>
    <dt>{t.folderSize}</dt>
    <dd>{#if plan}{t.transferSize(i18n.number(plan.files), plan.files === 1, i18n.bytes(plan.bytes))}{:else if !error}<span class="muted">{t.compressMeasure}</span>{/if}</dd>
    <dt>{t.freeHere}</dt>
    <dd>{plan ? i18n.bytes(plan.free) : ''}</dd>
    <dt>{t.expected}</dt>
    <dd>{gain ?? ''}</dd>
  </dl>
  {#if plan && !plan.fits}
    <div class="warn"><Icon name="warning" /><p>{t.mayNotFit(i18n.bytes(plan.free))}</p></div>
  {/if}
  <div class="row">
    <label for="archive-name">{t.archiveName}</label>
    <div class="named">
      <input id="archive-name" class="field" bind:value={name} oninput={() => (touched = true)} data-first autocomplete="off" spellcheck="false" />
      <span class="muted">{EXTENSION[format]}</span>
    </div>
  </div>
  <fieldset>
    <legend>{t.format}</legend>
    {#each [['zip', t.zip, t.zipHint], ['sevenZ', t.sevenZ, t.sevenZHint]] as const as [value, label, hint] (value)}
      <label class={{ on: format === value }}>
        <input type="radio" name="format" {value} bind:group={format} />
        <span>{label}<small>{hint}</small></span>
      </label>
    {/each}
  </fieldset>
  <p class="muted">{t.gainWhen}</p>
  {#snippet actions()}
    <button type="button" class="btn" onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn primary" disabled={!plan || blocked || working || !bare(name)}>{t.createArchive}</button>
  {/snippet}
</Dialog>

<style>
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 6px 16px; min-height: 76px; }
  dt { color: var(--ink-2); }
  .row { display: grid; gap: 4px; }
  .named { display: flex; align-items: center; gap: 8px; }
  fieldset { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin: 0; padding: 0; border: 0; min-width: 0; }
  legend { padding: 0 0 4px; }
  fieldset label { display: flex; gap: 8px; align-items: flex-start; padding: 8px 10px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); }
  fieldset label.on { border-color: var(--accent); background: var(--wash-weak); }
  input[type='radio'] { margin: 2px 0 0; accent-color: var(--accent); }
  small { display: block; font-size: 12px; color: var(--ink-2); }
  .warn { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--full); }
  .warn :global(svg) { margin-top: 1px; color: var(--full-ink); }
</style>
