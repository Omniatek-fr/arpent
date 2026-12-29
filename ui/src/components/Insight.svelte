<script lang="ts">
  import type { Category } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { app } from '../lib/state/app.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import Categories from './Categories.svelte';
  import Icon from './Icon.svelte';
  import TopFiles from './TopFiles.svelte';
  import Treemap from './Treemap.svelte';

  let { openMenu }: { openMenu: (x: number, y: number) => void } = $props();
  const t = $derived(i18n.t);
  type Tab = 'map' | 'top' | 'types';
  let tab = $state<Tab>('map');
  /** One category shown alone on the map. */
  let only = $state<Category | null>(null);

  const scan = $derived(app.scans[explorer.location]);
  const job = $derived(app.scanJob(explorer.location));
  const off = $derived(app.isOff(explorer.location));
  const tabs = $derived<[Tab, string][]>([['map', t.map], ['top', t.topFiles], ['types', t.byType]]);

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
    <div class="view" role="tabpanel" aria-label={tabs.find(([id]) => id === tab)![1]}>
      {#if tab === 'map'}<Treemap bind:only {openMenu} />
      {:else if tab === 'top'}<TopFiles {openMenu} />
      {:else}<Categories onpick={(c) => { only = c; tab = 'map'; }} />{/if}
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
  h2 { font-size: 15px; }
  .btn { margin-top: 6px; }
</style>
