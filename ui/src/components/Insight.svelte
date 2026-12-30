<script lang="ts">
  import type { Category } from '../lib/api';
  import { api } from '../lib/backend';
  import { i18n } from '../lib/i18n/index.svelte';
  import { parentOf } from '../lib/paths';
  import { goAbove, placeName } from '../lib/state/actions.svelte';
  import { app } from '../lib/state/app.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import { Follow } from '../lib/state/follow.svelte';
  import Cabinet from './Cabinet.svelte';
  import Categories from './Categories.svelte';
  import Icon from './Icon.svelte';
  import TopFiles from './TopFiles.svelte';

  let { openMenu }: { openMenu: (x: number, y: number) => void } = $props();
  const t = $derived(i18n.t);
  type Tab = 'cabinet' | 'top' | 'types';
  let tab = $state<Tab>('cabinet');
  /** One category shown alone in the cabinet. */
  let only = $state<Category | null>(null);

  const scan = $derived(app.scans[explorer.location]);
  const job = $derived(app.scanJob(explorer.location));
  const off = $derived(app.isOff(explorer.location));
  const tabs = $derived<[Tab, string][]>([['cabinet', t.cabinet], ['top', t.topFiles], ['types', t.byType]]);

  // The content of the folder is read for every tab: the header gives its total.
  const follow = new Follow((target) => api.contents(target));
  $effect(() => {
    void explorer.version;
    if (scan) follow.ask({ location: explorer.location, path: explorer.viewed });
  });
  // The shelves of the disk that was open before must not stay within reach.
  const answer = $derived(follow.answer?.target.location === explorer.location ? follow.answer : null);
  const target = $derived(answer?.target ?? { location: explorer.location, path: explorer.viewed });
  const above = $derived({ location: target.location, path: parentOf(target.path) });

  function tabKeys(e: KeyboardEvent) {
    const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const at = tabs.findIndex(([id]) => id === tab);
    tab = tabs[(at + step + tabs.length) % tabs.length]![0];
    (e.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-tab=${tab}]`)?.focus();
  }
</script>

<section class="insight" aria-label={t.panel}>
  {#if scan}
    <div class="head">
      <div class="tabs" role="tablist" tabindex="-1" aria-label={t.panel} onkeydown={tabKeys}>
        {#each tabs as [id, label] (id)}
          <button role="tab" data-tab={id} aria-selected={tab === id} tabindex={tab === id ? 0 : -1} onclick={() => (tab = id)}>{label}</button>
        {/each}
      </div>
      <div class="age">
        {#if job}<span class="cut">{t.scanProgress(i18n.number(job.progress.filesDone), i18n.bytes(job.progress.bytesDone))}</span>
        {:else}
          <span class="cut" title="{i18n.date(scan.finishedAt)}{scan.unreadable ? `, ${t.unreadable(i18n.number(scan.unreadable), scan.unreadable === 1)}` : ''}">{t.scannedAgo(i18n.age(scan.finishedAt))}{scan.unreadable ? `, ${t.unreadable(i18n.number(scan.unreadable), scan.unreadable === 1)}` : ''}</span>
          {#if !off}<button class="tool" title={t.rescan} aria-label={t.rescan} onclick={() => app.startScan(explorer.location)}><Icon name="refresh" size={14} /></button>{/if}
        {/if}
      </div>
    </div>
    <div class="shown">
      <button class="tool" disabled={!target.path} aria-label={target.path ? t.cabinetUp(placeName(above)) : t.cabinetTop} title={target.path ? t.cabinetUp(placeName(above)) : t.cabinetTop} onclick={() => goAbove(target)}><Icon name="up" size={14} /></button>
      <h2 class="cut name" title={placeName(target)} aria-live="polite">{placeName(target)}</h2>
      {#if follow.slow}<span class="muted" role="status">{t.cabinetReading}</span>
      {:else if answer?.value}
        <span class="muted files">{t.fileCount(i18n.number(answer.value.files), answer.value.files === 1)}</span>
        <strong>{i18n.bytes(answer.value.bytes)}</strong>
      {/if}
    </div>
    <div class="view" role="tabpanel" aria-label={tabs.find(([id]) => id === tab)![1]}>
      {#if tab === 'cabinet'}{#if answer}<Cabinet {answer} bind:only {openMenu} />{/if}
      {:else if tab === 'top'}<TopFiles {openMenu} />
      {:else}<Categories onpick={(c) => { only = c; tab = 'cabinet'; }} />{/if}
    </div>
  {:else if scan === null}
    <div class="first">
      <h2>{t.scanTitle}</h2>
      {#if off}<p>{t.scanOff}</p>
      {:else}
        <p>{t.scanBody}</p>
        <p class="muted">{t.scanDuration}</p>
        {#if job}
          <p role="status">{t.scanning}{t.colon}{t.scanProgress(i18n.number(job.progress.filesDone), i18n.bytes(job.progress.bytesDone))}</p>
        {:else}
          <button class="btn primary" onclick={() => app.startScan(explorer.location)}><Icon name="scan" />{t.scan}</button>
        {/if}
      {/if}
    </div>
  {/if}
</section>

<style>
  .insight { height: 100%; display: flex; flex-direction: column; min-width: 0; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 12px; height: 28px; padding: 0 4px 0 6px; border-bottom: 1px solid var(--line-2); flex: none; }
  .tabs { display: flex; flex: none; height: 100%; }
  [role='tab'] { position: relative; height: 100%; padding: 0 8px; border: 0; background: none; font-size: 12px; color: var(--ink-2); }
  [role='tab']:hover { color: var(--ink); background: var(--hover); }
  [aria-selected='true'] { color: var(--ink); font-weight: 600; }
  [aria-selected='true']::after { content: ''; position: absolute; inset: auto 8px -1px; height: 2px; background: var(--accent); }
  [role='tab']:focus-visible { outline-offset: -2px; }
  .age { display: flex; align-items: center; gap: 2px; min-width: 0; font-size: 12px; color: var(--ink-2); }
  .age .tool { height: 24px; min-width: 24px; padding: 0 4px; }
  .view { flex: 1; min-height: 0; }
  .first { display: grid; justify-items: start; gap: 10px; padding: 28px 24px; max-width: 60ch; }
  .first h2 { font-size: 15px; }
  .shown { display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 21px 0 11px; flex: none; container-type: inline-size; }
  .shown h2 { flex: 1; font-size: 15px; }
  .shown strong { font-size: 15px; font-weight: 600; white-space: nowrap; }
  .shown .muted { white-space: nowrap; }
  @container (max-width: 340px) { .files { display: none; } }
  .btn { margin-top: 6px; }
</style>
