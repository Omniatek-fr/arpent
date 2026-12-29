<script lang="ts">
  import { untrack } from 'svelte';
  import type { Job } from '../lib/api';
  import { api } from '../lib/backend';
  import { i18n } from '../lib/i18n/index.svelte';
  import { nameOf, shown } from '../lib/paths';
  import { allowed, describe, paste } from '../lib/state/actions.svelte';
  import { app } from '../lib/state/app.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import ErrorText from './ErrorText.svelte';
  import Icon from './Icon.svelte';

  const t = $derived(i18n.t);
  let open = $state(true);
  // Opens with the first operation and folds a while after the last one, unless
  // something needs to be read.
  const active = $derived(app.running.length > 0);
  $effect(() => {
    if (active) {
      open = true;
      return;
    }
    if (untrack(() => app.jobs.some((j) => j.state === 'failed' || skipped(j).length))) return;
    const timer = setTimeout(() => (open = false), 12_000);
    return () => clearTimeout(timer);
  });
  const jobs = $derived([...app.jobs].reverse());
  const first = $derived(app.running[0]);

  const part = (j: Job): number | null => (j.progress.bytesTotal ? Math.min(1, j.progress.bytesDone / j.progress.bytesTotal) : j.progress.filesTotal ? Math.min(1, j.progress.filesDone / j.progress.filesTotal) : null);
  const heading = (j: Job) => (j.phase === 'verifying' && j.state === 'running' ? t.verifying : t.jobRunning[j.kind]);
  function pace(j: Job): string {
    const rate = app.rates[j.id];
    const { bytesDone, bytesTotal, filesDone } = j.progress;
    const out = [
      // The bytes of an archive are counted twice, written then read back: a share is clearer.
      j.kind === 'archive' && bytesTotal ? i18n.percent(bytesDone / bytesTotal)
        : bytesTotal ? `${i18n.bytes(bytesDone)} / ${i18n.bytes(bytesTotal)}`
          : t.scanProgress(i18n.number(filesDone), i18n.bytes(bytesDone)),
    ];
    // The size read by a scan is not a throughput: folders are listed, files are not read.
    if (rate && j.kind !== 'scan' && rate.perSecond > 0) {
      out.push(t.perSecond(i18n.bytes(rate.perSecond)));
      if (bytesTotal) out.push(t.remaining(i18n.duration((bytesTotal - bytesDone) / rate.perSecond)));
    }
    return out.join(', ');
  }
  function outcome(j: Job): string {
    if (j.state === 'cancelled') return t.cancelled;
    if (j.archive) return t.doneArchive(i18n.bytes(j.archive.sourceBytes), i18n.bytes(j.archive.archiveBytes));
    if (!j.report || j.report.unmeasured) return t.done;
    const files = i18n.number(j.report.files);
    return j.kind === 'scan' ? t.doneScan(files, i18n.bytes(j.report.bytes)) : t.doneOp(files, j.report.files === 1, i18n.bytes(j.report.bytes));
  }
  /** Some errors mean something else for a whole archive than for one file. */
  function reason(j: Job): string | undefined {
    if (j.kind === 'archive' && j.error?.code === 'verificationFailed') return t.archiveDiffers;
    if (j.kind !== 'deleteSource') return undefined;
    return j.error?.code === 'sourceChanged' ? t.sourceDiffers : j.error?.code === 'verificationFailed' ? t.archiveAltered : undefined;
  }
  const skipped = (j: Job) => j.archive?.skipped ?? j.report?.skipped ?? [];
</script>

<footer>
  {#if open && jobs.length}
    <ul>
      {#each jobs as j (j.id)}
        {const p = $derived(part(j))}
        <li>
          <div class="what">
            <span class="kind">{heading(j)}</span>
            <span class="cut name" title={shown(j.title)}>{shown(j.title)}</span>
          </div>
          <div class="how">
            {#if j.state === 'running'}
              <div class={['meter', { unknown: p === null }]} role="progressbar" aria-label="{heading(j)}, {shown(j.title)}" aria-valuemin="0" aria-valuemax="100" aria-valuenow={p === null ? undefined : Math.round(p * 100)}>
                <div style:width={p === null ? '100%' : `${p * 100}%`}></div>
              </div>
              <div class="line muted"><span>{pace(j)}</span><span class="cut name current">{shown(nameOf(j.progress.current))}</span></div>
            {:else if j.state === 'failed' && j.error}
              <div class="failed"><Icon name="warning" size={14} /><ErrorText error={j.error} text={reason(j)} /></div>
            {:else}
              <div class="line">
                <Icon name={j.state === 'done' ? 'check' : 'close'} size={14} />
                <span>{outcome(j)}</span>
                {#if skipped(j).length}
                  <span>{t.skippedCount(skipped(j).length)}</span>
                  <button class="link" onclick={() => app.open({ kind: 'skipped', items: skipped(j) })}>{t.view}</button>
                {/if}
                {#if j.archive}
                  {const a = $derived(j.archive)}
                  <button class="link" onclick={() => explorer.show(a.archive.location, a.archive.path)}>{t.showArchive}</button>
                  {#if app.sourceOffered(j)}
                    <button class="link" onclick={() => app.open({ kind: 'source', job: j })}>{t.askSource}</button>
                  {/if}
                {/if}
              </div>
            {/if}
          </div>
          {#if j.state === 'running'}
            <button class="btn small" onclick={() => app.attempt(() => api.cancelJob(j.id))} aria-label="{t.stop}: {shown(j.title)}">{t.cancel}</button>
          {:else}
            <button class="tool" title={t.dismiss} aria-label="{t.dismiss}: {shown(j.title)}" onclick={() => app.dismissJob(j.id)}><Icon name="close" size={12} /></button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  <div class="bar">
    {#if app.clipboard}
      {const what = $derived(describe(app.clipboard.items))}
      <div class="clip">
        <Icon name={app.clipboard.operation === 'copy' ? 'copy' : 'cut'} size={14} />
        <span class="cut">{(app.clipboard.operation === 'copy' ? t.clipCopy : t.clipCut)(what)}</span>
        {#if app.view.screen === 'explorer'}<button class="link" disabled={!allowed.paste} onclick={() => paste()}>{t.pasteHere}</button>{/if}
        <button class="link" onclick={() => (app.clipboard = null)}>{t.clipClear}</button>
      </div>
    {/if}
    {#if open && jobs.length - app.running.length > 1}
      <button class="link all" onclick={() => jobs.filter((j) => j.state !== 'running').forEach((j) => app.dismissJob(j.id))}>{t.dismissAll}</button>
    {/if}
    <button class="tool toggle" aria-expanded={open} disabled={!jobs.length} title={open ? t.jobsHide : t.jobsShow} onclick={() => (open = !open)}>
      {#if first && !open && part(first) !== null}<span class="mini"><span style:width="{part(first)! * 100}%"></span></span>{/if}
      <span aria-live="polite">{app.running.length ? t.jobsRunning(app.running.length) : jobs.length ? t.jobsDone(jobs.length) : t.jobsIdle}</span>
      {#if jobs.length}<span class={['twist', { open }]}><Icon name="down" size={12} /></span>{/if}
    </button>
  </div>
</footer>

<style>
  footer { flex: none; border-top: 1px solid var(--line-2); background: var(--plane); position: relative; z-index: 5; }
  ul { max-height: 184px; overflow: auto; background: var(--surface); border-bottom: 1px solid var(--line); }
  li { display: grid; grid-template-columns: minmax(150px, 260px) minmax(0, 1fr) auto; align-items: center; gap: 16px; min-height: 44px; padding: 6px 12px; }
  li + li { border-top: 1px solid var(--line); }
  .what { display: grid; min-width: 0; }
  .kind { font-size: 12px; color: var(--ink-2); }
  .what .name { font-weight: 600; }
  .how { min-width: 0; }
  .meter { height: 6px; margin-bottom: 4px; background: var(--line); overflow: hidden; }
  .meter div { height: 100%; background: var(--accent); }
  .unknown div { background: repeating-linear-gradient(90deg, var(--accent) 0 12px, transparent 12px 24px); background-size: 24px 100%; animation: slide 900ms linear infinite; }
  @keyframes slide { to { background-position: 24px 0; } }
  .line { display: flex; align-items: center; gap: 12px; white-space: nowrap; min-width: 0; }
  .line :global(svg) { color: var(--ink-2); margin-right: -4px; }
  .line.muted { font-size: 12px; }
  .current { flex: 1; }
  .failed { display: flex; gap: 8px; }
  .failed > :global(svg) { margin-top: 2px; color: var(--danger); }
  .bar { display: flex; align-items: center; justify-content: space-between; gap: 16px; height: 30px; padding: 0 6px 0 12px; }
  .clip { display: flex; align-items: center; gap: 10px; min-width: 0; }
  .link { flex: none; }
  .link:disabled { color: var(--ink-3); text-decoration: none; }
  .all { margin-left: auto; }
  .toggle { margin-left: auto; height: 24px; }
  .all + .toggle { margin-left: 0; }
  .toggle:disabled { opacity: 1; }
  .toggle[aria-expanded='true'] { background: none; }
  .toggle:hover:not(:disabled) { background: var(--hover); }
  .twist { rotate: 180deg; transition: rotate 140ms ease-out; }
  .twist.open { rotate: 0deg; }
  .mini { width: 80px; height: 4px; background: var(--line); }
  .mini span { display: block; height: 100%; background: var(--accent); }
</style>
