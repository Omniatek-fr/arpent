<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { i18n } from '../lib/i18n/index.svelte';
  import { nameOf, shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import { duplicates, fullPath, SIZES } from '../lib/state/duplicates.svelte';
  import { pace, portion, reading } from '../lib/state/progress';
  import AsideList from './AsideList.svelte';
  import CopyGroups from './CopyGroups.svelte';
  import DuplicatesForm from './DuplicatesForm.svelte';
  import ErrorText from './ErrorText.svelte';
  import FolderPairs from './FolderPairs.svelte';
  import Icon from './Icon.svelte';
  import Meter from './Meter.svelte';

  const t = $derived(i18n.t);
  const results = $derived(duplicates.results);
  const form = $derived(duplicates.ready && (!results || duplicates.asking));
  const job = $derived(duplicates.job);
  const unread = $derived(job?.report?.skipped ?? []);
  const tabs = $derived([['folders', t.dup.byFolders], ['files', t.dup.byFiles]] as const);
  const marked = $derived(duplicates.marked);

  let scroller: HTMLElement;
  onMount(() => {
    duplicates.enter();
    scroller.scrollTop = duplicates.scroll;
    return () => duplicates.leave();
  });

  // New results come in above and below what is being read: that stays where it is.
  // With new numbers, a row is found again by what it shows.
  let held: { rows: { node: HTMLElement; anchor: string | undefined; y: number }[]; focus: HTMLElement | null } | null = null;
  let search: number | undefined;
  const watch = () => [duplicates.results, duplicates.opened, duplicates.batches, duplicates.openBatch, duplicates.groups];
  $effect.pre(() => {
    watch();
    held = null;
    if (!scroller) return;
    const box = scroller.getBoundingClientRect();
    const inView = (n: Element) => {
      const { top, bottom } = n.getBoundingClientRect();
      return bottom > box.top && top < box.bottom;
    };
    const focus = document.activeElement instanceof HTMLElement && scroller.contains(document.activeElement) ? document.activeElement : null;
    const own = focus?.closest<HTMLElement>('[data-row]');
    const open = scroller.querySelector<HTMLElement>('[data-row="open"]');
    const first = [own, open].filter((n) => !!n && inView(n)) as HTMLElement[];
    const others = first.length || scroller.scrollTop > 0 ? [...scroller.querySelectorAll<HTMLElement>('[data-row]')].filter(inView) : [];
    const rows = [...first, ...others].map((node) => ({ node, anchor: node.dataset.anchor, y: node.getBoundingClientRect().top }));
    if (rows.length) held = { rows, focus };
  });
  $effect(() => {
    watch();
    const renumbered = search !== duplicates.results?.search;
    search = duplicates.results?.search;
    if (!held) return;
    const now = renumbered ? new Map([...scroller.querySelectorAll<HTMLElement>('[data-row]')].map((n) => [n.dataset.anchor, n])) : null;
    for (const { node, anchor, y } of held.rows) {
      const row = now ? now.get(anchor) : node.isConnected ? node : null;
      if (!row) continue;
      scroller.scrollTop += row.getBoundingClientRect().top - y;
      break;
    }
    // A row that moves in the list loses the focus.
    if (held.focus?.isConnected && document.activeElement === document.body) held.focus.focus({ preventScroll: true });
  });

  // Asked from the list of operations.
  $effect(() => {
    if (!duplicates.seeking || !duplicates.ready || !duplicates.batches.length) return;
    untrack(() => (duplicates.seeking = false));
    void tick().then(() => {
      const title = document.getElementById('aside-title');
      title?.scrollIntoView({ block: 'start' });
      title?.focus({ preventScroll: true });
    });
  });

  function tabKeys(e: KeyboardEvent) {
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
    e.preventDefault();
    duplicates.view = duplicates.view === 'folders' ? 'files' : 'folders';
    (e.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-tab=${duplicates.view}]`)?.focus();
  }
</script>

<div class="screen">
  <div class="page" bind:this={scroller} onscroll={() => (duplicates.scroll = scroller.scrollTop)}>
    <header>
      <h1>{t.dup.title}</h1>
      {#if results && duplicates.ready}
        {#if form}<button class="btn" onclick={() => (duplicates.asking = false)}><Icon name="back" size={14} />{t.dup.toResults}</button>
        {:else}<button class="btn" onclick={() => (duplicates.asking = true)}><Icon name="duplicates" size={14} />{t.dup.newSearch}</button>{/if}
      {/if}
    </header>

    {#if form}
      <DuplicatesForm />
      <AsideList />
    {:else if results}
      <p class="params muted">
        {results.params.places.map(fullPath).join(', ')}. {t.dup.andMore(i18n.bytes(results.params.minSize))}, {results.params.across ? t.dup.between : t.dup.inside}.
      </p>

      {#if duplicates.searching}
        <section class="state" aria-label={t.dup.searching}>
          <div class="line">
            <strong>{t.dup.searching}</strong>
            {#if job}<span class="muted">{pace(job)}</span>{/if}
            <button class="btn small" onclick={() => duplicates.pause()}><Icon name="pause" size={12} />{t.dup.pause}</button>
          </div>
          {#if job}
            <Meter value={portion(job)} label={t.dup.searching} />
            <div class="current cut name muted">{shown(nameOf(reading(job))) || '\u00a0'}</div>
          {/if}
          <p class="muted">{t.dup.pauseHint}</p>
        </section>
      {:else if results.state === 'stopped'}
        {const failed = $derived(job?.state === 'failed' ? job.error : null)}
        <section class={['state', { failed }]} aria-label={failed ? t.dup.failed : t.dup.paused}>
          <div class="line">
            <strong>{failed ? t.dup.failed : t.dup.paused}</strong>
            <button class="btn small primary" disabled={duplicates.starting || !!duplicates.blocked} onclick={() => duplicates.search(results.params)}><Icon name="play" size={12} />{t.dup.resume}</button>
          </div>
          {#if failed}<ErrorText error={failed} />{/if}
          <p class="muted">{t.dup.pausedHint}{results.params.places.some((p) => app.scanJob(p.location)) ? ` ${t.dup.scanGoesOn}` : ''}</p>
        </section>
      {/if}

      {#if results.groups}
        <dl class="sum">
          <div><dt>{t.dup.canFree}</dt><dd>{i18n.bytes(results.excess)}</dd></div>
          <div><dt>{t.dup.filesSeveral}</dt><dd>{i18n.number(results.files)}</dd></div>
        </dl>
      {/if}
      {#if unread.length}
        <p class="unread"><Icon name="warning" size={14} />{t.dup.unreadable(i18n.number(unread.length), unread.length === 1)}
          <button class="link" onclick={() => app.open({ kind: 'skipped', items: unread })}>{t.view}</button></p>
      {/if}

      {#if results.sameFile}<p class="muted same">{t.dup.sameFile(i18n.number(results.sameFile), results.sameFile === 1)}</p>{/if}

      <AsideList />

      {#if duplicates.restored && !duplicates.searching}
        <div class="restored" role="status">
          <p>{t.dup.restored}</p>
          <button class="btn small" disabled={duplicates.starting || !!duplicates.blocked} onclick={() => duplicates.search(results.params)}><Icon name="refresh" size={14} />{t.dup.again}</button>
        </div>
      {/if}

      {#if results.groups}
        <div class="tabs" role="tablist" tabindex="-1" aria-label={t.dup.views} onkeydown={tabKeys}>
          {#each tabs as [id, label] (id)}
            <button role="tab" id="dup-{id}" data-tab={id} aria-controls="dup-panel" aria-selected={duplicates.view === id} tabindex={duplicates.view === id ? 0 : -1} onclick={() => (duplicates.view = id)}>{label}</button>
          {/each}
        </div>
        <div id="dup-panel" role="tabpanel" aria-labelledby="dup-{duplicates.view}">
          {#if duplicates.view === 'folders'}<FolderPairs {results} />{:else}<CopyGroups {results} />{/if}
        </div>
      {:else if duplicates.cleared}
        {#if !duplicates.restored}<p class="none">{t.dup.noneLeft}</p><p class="muted">{t.dup.noneLeftHint}</p>{/if}
      {:else if results.state !== 'complete'}<p class="none">{t.dup.noneYet}</p>
      {:else if !duplicates.restored}
        <p class="none">{t.dup.none(i18n.bytes(results.params.minSize))}</p>
        <p class="muted">{results.params.minSize > SIZES[0]! ? t.dup.noneHint : t.dup.noneHintPlaces}</p>
      {/if}
    {/if}
  </div>

  {#if !form && results?.groups && duplicates.view === 'files'}
    <div class="action" role="toolbar" aria-label={t.actions}>
      <span class={{ muted: !marked.files }} aria-live="polite">{marked.files ? t.dup.checkedCount(i18n.number(marked.files), marked.files === 1, i18n.bytes(marked.bytes)) : t.dup.checkedNone}</span>
      {#if marked.files}<button class="link" onclick={() => duplicates.uncheck()}>{t.dup.uncheck}</button>{/if}
      <span class="why muted">{(marked.files && duplicates.blocked) || ''}</span>
      <button class="btn primary" disabled={!marked.files || !!duplicates.blocked || duplicates.planning} onclick={() => duplicates.ask({ search: results.search, groups: marked.groups })}>{t.dup.setAside}</button>
    </div>
  {/if}
</div>

<style>
  .screen { height: 100%; display: flex; flex-direction: column; }
  /* The position is kept by hand: the browser must not correct it as well. */
  .page { position: relative; flex: 1; min-height: 0; overflow: auto; overflow-anchor: none; padding: 16px 24px 32px; container-type: inline-size; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  h1 { font-size: 20px; line-height: 28px; }
  .params { margin-top: 2px; overflow-wrap: anywhere; }
  .state { display: grid; gap: 6px; margin-top: 14px; padding: 10px 12px 12px; border: 1px solid var(--line-2); background: var(--raised); }
  .state.failed { border-color: var(--danger); }
  .state p { font-size: 12px; }
  .line { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .line .btn { margin-left: auto; }
  .current { font-size: 12px; }
  .sum { display: flex; flex-wrap: wrap; gap: 4px 40px; margin-top: 14px; }
  dt { color: var(--ink-2); }
  dd { font-size: 20px; font-weight: 600; line-height: 1.3; }
  .unread { display: flex; align-items: center; gap: 6px; margin-top: 10px; }
  .unread :global(svg) { color: var(--full-ink); }
  .same { margin-top: 10px; font-size: 12px; }
  .restored { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin-top: 22px; padding: 8px 12px; border: 1px solid var(--line-2); background: var(--wash-weak); }
  .tabs { position: sticky; top: -16px; z-index: 3; display: flex; height: 34px; margin-top: 22px; border-bottom: 1px solid var(--line-2); background: var(--surface); }
  [role='tab'] { position: relative; height: 100%; padding: 0 12px; border: 0; background: none; color: var(--ink-2); }
  [role='tab']:hover { color: var(--ink); background: var(--hover); }
  [role='tab'][aria-selected='true'] { color: var(--ink); font-weight: 600; }
  [aria-selected='true']::after { content: ''; position: absolute; inset: auto 12px -1px; height: 2px; background: var(--accent); }
  [role='tab']:focus-visible { outline-offset: -2px; }
  .none { margin-top: 24px; font-weight: 600; }
  .action { display: flex; align-items: center; gap: 14px; flex: none; min-height: 44px; padding: 6px 24px; border-top: 1px solid var(--line-2); background: var(--plane); }
  .action .link { flex: none; }
  .why { margin-left: auto; text-align: right; font-size: 12px; }
</style>
