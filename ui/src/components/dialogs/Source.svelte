<script lang="ts">
  import type { Job } from '../../lib/api';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { nameOf, shown } from '../../lib/paths';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import SkippedList from '../SkippedList.svelte';

  let { job }: { job: Job } = $props();
  const t = $derived(i18n.t);
  const report = $derived(job.archive!);
  const gain = $derived(report.sourceBytes - report.archiveBytes);
  const missing = $derived(report.skipped.length);

  function submit() {
    if (report.canDeleteSource) void app.deleteSource(job);
    app.close();
  }
</script>

<Dialog title={report.canDeleteSource ? t.sourceTitle : t.sourceKeptTitle} onsubmit={submit} width={480}>
  {#if report.canDeleteSource}
    <p>{t.sourceBody(shown(nameOf(report.source.path)))}</p>
  {:else}
    <p>{missing ? t.sourceKeptBody(i18n.number(missing), missing === 1) : t.sourceKeptNoList}</p>
    {#if missing}<SkippedList items={report.skipped} />{/if}
  {/if}
  <dl>
    <dt>{t.sourceSize}</dt>
    <dd><span class="bar source"></span></dd>
    <dd class="figure">{i18n.bytes(report.sourceBytes)}</dd>
    <dt>{t.archiveSize}</dt>
    <dd><span class="bar" style:width="{Math.min(100, (100 * report.archiveBytes) / Math.max(1, report.sourceBytes))}%"></span></dd>
    <dd class="figure">{i18n.bytes(report.archiveBytes)}</dd>
    {#if report.canDeleteSource}
      <dt class="gain">{t.gain}</dt>
      <dd class="gain wide">{gain > 0 ? `${i18n.bytes(gain)} (${i18n.percent(gain / report.sourceBytes)})` : t.gainNegative}</dd>
    {/if}
  </dl>
  {#if report.canDeleteSource}
    <p>{report.sourceToTrash ? t.sourceTrash : t.sourceForever} {t.sourceCheck}</p>
  {/if}
  {#if app.questionsLeft > 0}<p class="muted">{t.questionsLeft(app.questionsLeft)}</p>{/if}
  {#snippet actions()}
    {#if report.canDeleteSource}
      <button type="button" class="btn" data-first onclick={() => app.close()}>{t.keepBothSource}</button>
      <button class="btn danger">{t.deleteSourceGo}</button>
    {:else}
      <button class="btn primary" data-first>{t.close}</button>
    {/if}
  {/snippet}
</Dialog>

<style>
  dl { display: grid; grid-template-columns: max-content 1fr max-content; align-items: center; gap: 8px 14px; padding: 12px 0; border-block: 1px solid var(--line); }
  dt { color: var(--ink-2); }
  .bar { display: block; height: 12px; min-width: 2px; background: var(--gauge); }
  .bar.source { background: none; border: 1px solid var(--line-2); }
  .figure { text-align: right; }
  .gain { color: var(--ink); font-weight: 600; }
  .wide { grid-column: 2 / -1; text-align: right; }
</style>
