<script lang="ts">
  import type { DuplicateResults } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { nameOf, shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import { duplicates, fullPath, keyOf, whereIs } from '../lib/state/duplicates.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import Icon from './Icon.svelte';

  let { results }: { results: DuplicateResults } = $props();
  const t = $derived(i18n.t);
</script>

<ul>
  {#each duplicates.groups as g (g.id)}
    {const checked = $derived(duplicates.checkedIn(g))}
    {const title = $derived(shown(nameOf(g.copies[0]!.path)))}
    <li class="group" data-row="" data-anchor={keyOf(g.copies[0]!)}>
      <div class="head">
        <h3 class="cut name">{title}</h3>
        <span class="muted">{t.dup.copies(i18n.number(g.count))}, {t.dup.each(i18n.bytes(g.size))}</span>
        <b>{t.dup.toGain(i18n.bytes(g.size * (g.count - 1)))}</b>
      </div>
      <ul>
        {#each g.copies as c, i (keyOf(c))}
          {const on = $derived(checked.includes(i))}
          {const last = $derived(!on && checked.length === g.count - 1)}
          {const locked = $derived(!!app.location(c.location)?.readOnly)}
          <li class="copy">
            <label title={last ? t.dup.lastCopy : locked ? t.dup.readOnly : fullPath(c)}>
              <input type="checkbox" checked={on} disabled={last || locked} onchange={(e) => duplicates.check(g, c, e.currentTarget.checked)} />
              <span class="cut"><span class="name">{shown(nameOf(c.path))}</span><span class="muted name where">{whereIs(c)}</span></span>
              <small>{last ? t.dup.lastCopy : locked ? t.readOnly : ''}</small>
              <span class="date">{c.modified === null ? '' : i18n.date(c.modified)}</span>
            </label>
            <button class="tool" title={t.showInFolder} aria-label={t.dup.showFile(fullPath(c))} onclick={() => explorer.show(c.location, c.path)}><Icon name="folder" size={14} /></button>
          </li>
        {/each}
        {#if g.count > g.copies.length}<li class="rest muted">{t.dup.moreCopies(i18n.number(g.count - g.copies.length), g.count - g.copies.length === 1)}</li>{/if}
      </ul>
    </li>
  {/each}
</ul>
{#if duplicates.groups.length < results.groups}
  <div class="more muted">
    <span>{t.dup.shownOf(i18n.number(duplicates.groups.length), i18n.number(results.groups))}</span>
    {#if duplicates.loadingGroups}<span role="status">{t.dup.reading}</span>
    {:else}<button class="link" onclick={() => duplicates.moreGroups()}>{t.dup.showMore}</button>{/if}
  </div>
{/if}

<style>
  .group { padding: 10px 0 8px; border-bottom: 1px solid var(--line); }
  .head { display: flex; align-items: baseline; gap: 12px; padding: 0 8px 4px 4px; white-space: nowrap; }
  h3 { flex: 0 1 auto; font-size: 13px; }
  .head .muted { font-size: 12px; }
  b { margin-left: auto; font-weight: 600; }
  .copy { display: flex; align-items: center; }
  .copy:hover { background: var(--wash-weak); }
  label { flex: 1; min-width: 0; display: grid; grid-template-columns: 14px minmax(0, 1fr) auto 112px; align-items: center; gap: 10px; min-height: 28px; padding-left: 16px; }
  input { margin: 0; accent-color: var(--accent); }
  .rest { padding: 4px 0 4px 40px; font-size: 12px; }
  .where { margin-left: 8px; font-size: 12px; }
  small, .date { font-size: 12px; color: var(--ink-2); white-space: nowrap; }
  .date { text-align: right; }
  .tool { height: 26px; margin: 0 2px 0 6px; }
  .more { display: flex; gap: 12px; padding: 12px 4px; }
  @container (max-width: 640px) { label { grid-template-columns: 14px minmax(0, 1fr) auto; } .date { display: none; } }
</style>
