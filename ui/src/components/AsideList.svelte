<script lang="ts">
  // What was set aside, until it is emptied or put back.
  import type { AsideBatch } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import { duplicates, fullPath, locationName } from '../lib/state/duplicates.svelte';
  import Icon from './Icon.svelte';

  const t = $derived(i18n.t);
  const FEW = 3;
  let all = $state(false);
  const { batches, blocked } = $derived(duplicates);
  const rest = $derived(batches.length - FEW);
  const seen = $derived(all || rest < 1 ? batches : batches.slice(0, FEW));
  const files = $derived(batches.reduce((a, b) => a + b.files, 0));
  const bytes = $derived(batches.reduce((a, b) => a + b.bytes, 0));
  const readOnly = (b: AsideBatch) => !!app.location(b.location)?.readOnly;
</script>

{#if batches.length}
  <section aria-labelledby="aside-title">
    <div class="title">
      <h2 id="aside-title" tabindex="-1">{t.dup.aside}</h2>
      <span class="muted">{t.transferSize(i18n.number(files), files === 1, i18n.bytes(bytes))}</span>
    </div>
    <p class="muted hint">{t.dup.asideHint}{blocked ? ` ${blocked}` : ''}</p>
    <ul>
      {#each seen as b (b.id)}
        {const open = $derived(duplicates.openBatch?.id === b.id ? duplicates.openBatch : null)}
        {const when = $derived(i18n.date(b.at))}
        <li>
          <div class="batch">
            <button class="show" aria-expanded={!!open} aria-label={t.dup.asideShow(when)} onclick={() => duplicates.showBatch(b.id)}>
              <span class={['twist', { open }]}><Icon name="right" size={12} /></span>{when}
            </button>
            <span class="where">
              <span class="cut name">{locationName(b.location)}</span>
              {#if app.location(b.location)}<button class="folder cut name" title={fullPath({ location: b.location, path: b.folder })} onclick={() => app.go({ screen: 'explorer', location: b.location, path: b.folder })}>{shown(b.folder)}</button>
              {:else}<span class="folder cut name">{shown(b.folder)}</span>{/if}
            </span>
            <span class="figures">{t.transferSize(i18n.number(b.files), b.files === 1, i18n.bytes(b.bytes))}</span>
            <span class="buttons">
              <button class="btn small" disabled={!!blocked || readOnly(b)} onclick={() => duplicates.restore(b)}><Icon name="undo" size={14} />{t.dup.restore}</button>
              <button class="btn small danger" disabled={!!blocked || readOnly(b)} onclick={() => app.open({ kind: 'emptyAside', batch: b })}>{t.dup.empty}</button>
            </span>
          </div>
          {#if duplicates.missing.has(b.id)}
            <div class="missing" role="alert">
              <Icon name="warning" size={14} />
              <p>{t.dup.missing} {t.dup.missingHint}</p>
              <button class="btn small" onclick={() => app.open({ kind: 'forgetAside', batch: b })}>{t.dup.forget}</button>
            </div>
          {/if}
          {#if open}
            <ul class="files" aria-label={t.dup.asideFiles}>
              {#each open.files as f, i (i)}<li><span class="cut name" title={shown(f.path)}>{shown(f.path)}</span><span>{i18n.bytes(f.size)}</span></li>{/each}
              {#if open.loading}<li class="muted" role="status">{t.dup.reading}</li>
              {:else if open.files.length < b.files}
                <li class="muted"><span>{t.dup.shownOf(i18n.number(open.files.length), i18n.number(b.files))} <button class="link" onclick={() => duplicates.moreAside()}>{t.dup.showMore}</button></span></li>
              {/if}
            </ul>
          {/if}
        </li>
      {/each}
    </ul>
    {#if rest > 0}<button class="link others" onclick={() => (all = !all)}>{all ? t.dup.fewerBatches : t.dup.moreBatches(i18n.number(rest), rest === 1)}</button>{/if}
  </section>
{/if}

<style>
  section { margin-top: 22px; }
  .title { display: flex; align-items: baseline; gap: 12px; }
  h2 { font-size: 14px; scroll-margin-top: 12px; }
  .hint { padding-bottom: 8px; border-bottom: 1px solid var(--line-2); font-size: 12px; }
  section > ul > li { border-bottom: 1px solid var(--line); }
  .batch { display: grid; grid-template-columns: max-content minmax(100px, 1fr) max-content max-content; align-items: center; gap: 4px 16px; padding: 6px 0; }
  .show { display: flex; align-items: center; gap: 8px; height: 26px; padding: 0 6px 0 4px; border: 0; border-radius: var(--radius); background: none; }
  .show:hover { background: var(--hover); }
  .twist :global(svg) { transition: rotate 120ms ease-out; color: var(--ink-2); }
  .twist.open :global(svg) { rotate: 90deg; }
  .where { display: grid; justify-items: start; min-width: 0; line-height: 1.3; }
  .where > * { max-width: 100%; }
  .folder { padding: 0; border: 0; background: none; font-size: 12px; color: var(--ink-2); }
  button.folder:hover { color: var(--accent); text-decoration: underline; text-underline-offset: 3px; }
  .figures { white-space: nowrap; }
  .buttons { display: flex; gap: 6px; }
  .missing { display: flex; align-items: flex-start; gap: 8px; margin: 0 0 8px 22px; padding: 8px 10px; border: 1px solid var(--full); }
  .missing :global(svg) { margin-top: 2px; color: var(--full-ink); }
  .missing p { flex: 1; }
  .files { max-height: 236px; margin: 0 0 8px 22px; overflow: auto; border: 1px solid var(--line); background: var(--raised); }
  .files li { display: flex; justify-content: space-between; gap: 12px; padding: 0 10px; line-height: 24px; }
  .files li + li { border-top: 1px solid var(--line); }
  .files li > :last-child { flex: none; }
  .others { margin-top: 8px; }
  @container (max-width: 720px) {
    .batch { grid-template-columns: max-content minmax(0, 1fr) max-content; }
    .buttons { grid-column: 2 / -1; justify-content: flex-end; }
  }
</style>
