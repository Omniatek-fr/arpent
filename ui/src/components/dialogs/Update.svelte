<script lang="ts">
  import type { ApiError, UpdateInfo } from '../../lib/api';
  import { api, toApiError } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { shown } from '../../lib/paths';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import ErrorText from '../ErrorText.svelte';
  import Icon from '../Icon.svelte';

  let { update }: { update: UpdateInfo } = $props();
  const t = $derived(i18n.t);
  const notes = $derived(((i18n.lang === 'fr' && update.notesFr) || update.notes).split('\n').map((l) => l.trim()).filter(Boolean));
  const obstacle = $derived(app.running.length ? t.updateBusy : app.questionWaits ? t.updateQuestion : null);
  const why = $derived.by(() => {
    if (error?.code === 'unreachable') return t.updateOffline;
    if (error?.code === 'io') return t.updateNotInstalled;
    return error?.code === 'notFound' ? t.updateNoInfo : undefined;
  });
  let step = $state<'ready' | 'download' | 'install'>('ready');
  let download = $state.raw<{ done: number; total: number | null }>({ done: 0, total: null });
  let error = $state.raw<ApiError | null>(null);

  $effect(() => {
    const stop = api.onUpdate((d) => {
      download = d;
      if (d.total && d.done >= d.total) step = 'install';
    });
    return () => {
      stop();
      if (step === 'download') void api.cancelUpdate();
    };
  });

  async function submit() {
    if (step !== 'ready' || (obstacle && update.how !== 'page')) return;
    if (update.how === 'page') {
      await app.attempt(() => api.openLink('download'));
      return app.close();
    }
    error = null;
    download = { done: 0, total: null };
    step = 'download';
    try {
      await api.installUpdate();
    } catch (e) {
      const failure = toApiError(e);
      if (failure.code !== 'cancelled') error = failure;
    }
    step = 'ready';
  }
  function later() {
    if (step === 'download') return void api.cancelUpdate();
    app.close();
    void app.attempt(() => api.putOffUpdate(update.version));
  }
</script>

<Dialog title={t.updateTitle(shown(update.version))} onsubmit={submit} width={500} locked={step === 'install'}>
  <p class="muted">{t.updateFrom(shown(update.current))}</p>
  {#if error}
    <div class="refused" role="alert"><Icon name="warning" /><div><ErrorText {error} text={why} /><p>{t.updateStopped}</p></div></div>
  {/if}
  {#if notes.length}
    <h3>{t.updateNews}</h3>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <ul class="notes" tabindex="0" aria-label={t.updateNews}>
      {#each notes as line, i (i)}<li class={{ plain: !/^[-*] /.test(line) }}>{shown(line.replace(/^[-*] /, ''))}</li>{/each}
    </ul>
  {/if}
  {#if step === 'ready'}
    <p>{update.how === 'page' ? t.updatePage : update.how === 'password' ? t.updatePassword : t.updateDirect}</p>
    {#if obstacle && update.how !== 'page'}<div class="warn"><Icon name="warning" /><p>{obstacle}</p></div>{/if}
  {:else}
    <div class="progress" role="status">
      <span>{step === 'install' ? t.updateInstalling : t.updateDownloading}</span>
      <progress max={download.total ?? undefined} value={download.total ? download.done : undefined}></progress>
      <span class="muted">{i18n.bytes(download.done)}{download.total ? ` / ${i18n.bytes(download.total)}` : ''}</span>
    </div>
  {/if}
  {#snippet actions()}
    {#if error}<button type="button" class="btn" onclick={() => app.attempt(() => api.openLink('download'))}>{t.updateOpenPage}</button>{/if}
    <button type="button" class="btn" disabled={step === 'install'} onclick={later}>{step === 'download' ? t.cancel : t.updateLater}</button>
    <button class="btn primary" data-first disabled={step !== 'ready' || (!!obstacle && update.how !== 'page')}>{update.how === 'page' ? t.updateOpenPage : t.updateInstall}</button>
  {/snippet}
</Dialog>

<style>
  h3 { font-size: 13px; }
  .notes { max-height: 220px; margin: 0; padding: 8px 12px 8px 28px; overflow: auto; border: 1px solid var(--line); background: var(--raised); list-style: disc; }
  .notes li { padding: 2px 0; line-height: 20px; overflow-wrap: anywhere; }
  .notes .plain { margin-left: -16px; list-style: none; }
  .progress { display: grid; grid-template-columns: 1fr auto; gap: 6px 12px; }
  progress { grid-column: 1 / -1; grid-row: 2; width: 100%; height: 6px; accent-color: var(--accent); }
  .refused, .warn { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--danger); background: var(--danger-wash); }
  .warn { border-color: var(--full); background: none; }
  .refused p { margin-top: 6px; }
  .refused > :global(svg) { margin-top: 1px; color: var(--danger); }
  .warn > :global(svg) { margin-top: 1px; color: var(--full-ink); }
</style>
