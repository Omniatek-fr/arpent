<script lang="ts">
  import type { Copy, DuplicatePair, DuplicateResults, Side } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import { duplicates, fullPath, oneFolder, pairKey, sideName, whereIs } from '../lib/state/duplicates.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import Icon from './Icon.svelte';

  let { results }: { results: DuplicateResults } = $props();
  const t = $derived(i18n.t);
  const count = (n: number, text: (n: string, one: boolean) => string) => text(i18n.number(n), n === 1);

  /** How much of one folder is in the other. */
  const covers = (p: DuplicatePair, from: 'a' | 'b'): string | null => {
    const total = from === 'a' ? p.filesInA : p.filesInB;
    if (total === null || total < p.files) return null;
    const [x, y] = from === 'a' ? ['A', 'B'] as const : ['B', 'A'] as const;
    const size = i18n.bytes(results.params.minSize);
    const cover = total === p.files ? t.dup.coverAll(x, y, size) : t.dup.cover(i18n.number(p.files), p.files === 1, i18n.number(total), x, y, size);
    // Nobody should read here that the whole folder has a copy.
    const others = (from === 'a' ? (p.allInA ?? 0) : (p.allInB ?? 0)) - total;
    return others > 0 ? `${cover} ${t.dup.alsoHolds(x, i18n.number(others), others === 1)}` : cover;
  };
  /** The folder that is the most contained in the other says the most. */
  const best = (p: DuplicatePair) => ((p.filesInB ?? Infinity) < (p.filesInA ?? Infinity) ? covers(p, 'b') : covers(p, 'a')) ?? covers(p, 'b');
  const locked = (s: Side) => !!app.location(s.location)?.readOnly;
  /** Path of a file below the folder of its pair. */
  const below = (c: Copy, s: Side) => shown(s.path ? c.path.slice(s.path.length + 1) : c.path);
  const openFolder = (s: Side) => app.go({ screen: 'explorer', location: s.location, path: s.path });

  function ask(p: DuplicatePair) {
    const side = oneFolder(p) ? 'b' : duplicates.keep === 'a' ? 'b' : 'a';
    if (!oneFolder(p) && !duplicates.keep) return;
    void duplicates.ask({ search: results.search, pair: p.id, side }, oneFolder(p) ? null : fullPath(side === 'b' ? p.a : p.b));
  }
</script>

{#snippet folder(s: Side, letter: string)}
  <span class="side" title={fullPath(s)}>
    {#if letter}<span class="letter">{letter}</span>{:else}<Icon name="folder" />{/if}
    <span class="cut"><b class="name">{sideName(s)}</b>{#if s.path}<span class="muted name where">{whereIs(s)}</span>{/if}</span>
  </span>
{/snippet}

{#snippet file(c: Copy, s: Side)}
  <button class="file cut name" title={t.dup.showFile(fullPath(c))} onclick={() => explorer.show(c.location, c.path)}>{below(c, s)}</button>
{/snippet}

<ul>
  {#each results.pairs as p (p.id)}
    {const same = $derived(oneFolder(p))}
    {const open = $derived(duplicates.isOpen(p))}
    <li data-row={open ? 'open' : ''} data-anchor={pairKey(p)}>
      <button class="head" aria-expanded={open} onclick={() => duplicates.open(p)}>
        <span class={['twist', { open }]}><Icon name="right" size={12} /></span>
        <span class="sides">
          {#if same}{@render folder(p.a, '')}{:else}{@render folder(p.a, 'A')}{@render folder(p.b, 'B')}{/if}
          <span class="note">
            <span>{same ? t.dup.sideBySide : best(p) ?? ''}</span>
            {#if p.program}<span class="tag"><Icon name="warning" size={12} />{t.dup.program}</span>{/if}
            {#if p.acrossDisks}<span class="tag"><Icon name="warning" size={12} />{t.dup.otherDisk}</span>{/if}
          </span>
        </span>
        <span class="figures"><b>{t.dup.toGain(i18n.bytes(p.bytes))}</b><span class="muted">{count(p.files, same ? t.dup.extra : t.dup.inCommon)}</span></span>
      </button>

      {#if open}
        {const opened = $derived(duplicates.opened!)}
        {const blocked = $derived(duplicates.blocked)}
        {const stuck = $derived(same && locked(p.a) ? t.dup.readOnly : null)}
        <div class="detail">
          {#if same}
            <p>{t.dup.keepOne} <button class="link" onclick={() => openFolder(p.a)}>{t.dup.showFolder(sideName(p.a))}</button></p>
          {:else}
            <fieldset>
              <legend>{t.dup.keepWhich}</legend>
              {#each ['a', 'b'] as const as side (side)}
                {const other = $derived(side === 'a' ? p.b : p.a)}
                {const letter = $derived(side.toUpperCase())}
                {const otherLetter = $derived(side === 'a' ? 'B' : 'A')}
                <div class="choice">
                  <label class={{ off: locked(other) }}>
                    <input type="radio" name="keep" value={side} disabled={locked(other)} bind:group={duplicates.keep} />
                    <span>
                      <b>{t.dup.keep(letter)}</b> <span class="name path">{fullPath(p[side])}</span>
                      <small>{locked(other) ? t.dup.keepReadOnly(otherLetter) : t.dup.keepHint(i18n.number(p.files), p.files === 1, otherLetter)}{covers(p, side === 'a' ? 'b' : 'a') ? ` ${covers(p, side === 'a' ? 'b' : 'a')}` : ''}</small>
                    </span>
                  </label>
                  <button class="tool" title={t.dup.showFolder(fullPath(p[side]))} aria-label={t.dup.showFolder(fullPath(p[side]))} onclick={() => openFolder(p[side])}><Icon name="folder" /></button>
                </div>
              {/each}
            </fieldset>
          {/if}
          <div class="go">
            <button class="btn primary" disabled={(!same && !duplicates.keep) || !!stuck || !!blocked || duplicates.planning} onclick={() => ask(p)}>{t.dup.setAside}</button>
            <span class="muted">{stuck ?? blocked ?? (!same && !duplicates.keep ? t.dup.chooseFirst : '')}</span>
          </div>

          {const state = $derived((side: 'a' | 'b') => (same ? (side === 'a' ? t.dup.stays : t.dup.goesAside) : !duplicates.keep ? '' : duplicates.keep === side ? t.dup.stays : t.dup.goesAside))}
          <div class="files" role="table" aria-label={count(p.files, same ? t.dup.extra : t.dup.inCommon)}>
            <div class="row top" role="row">
              {#each ['a', 'b'] as const as side (side)}
                <span role="columnheader" class="cut">{#if same}{state(side)}{:else}{side.toUpperCase()}{t.colon}{sideName(p[side])}{state(side) ? `, ${state(side)}` : ''}{/if}</span>
              {/each}
              <span role="columnheader" class="size">{t.size}</span>
            </div>
            {#each opened.files as m, i (i)}
              <div class="row" role="row">
                <span role="cell" class={['cell', { goes: state('a') === t.dup.goesAside }]}>{@render file(m.a, p.a)}</span>
                <span role="cell" class={['cell', { goes: state('b') === t.dup.goesAside }]}>{@render file(m.b, p.b)}</span>
                <span role="cell" class="size">{i18n.bytes(m.size)}</span>
              </div>
            {/each}
          </div>
          {#if opened.loading}<div class="more muted" role="status">{t.dup.reading}</div>
          {:else if opened.files.length < p.rows}
            <div class="more muted">
              <span>{t.dup.shownOf(i18n.number(opened.files.length), i18n.number(p.rows))}</span>
              <button class="link" onclick={() => duplicates.moreFiles()}>{t.dup.showMore}</button>
            </div>
          {/if}
        </div>
      {/if}
    </li>
  {/each}
</ul>
{#if results.unpaired || !results.pairs.length}
  <p class="rest">
    {results.unpaired && results.pairs.length ? count(results.unpaired, t.dup.unpaired) : t.dup.unpairedAll}
    <button class="link" onclick={() => (duplicates.view = 'files')}>{t.dup.seeByFiles}</button>
  </p>
{/if}
{#if results.morePairs}<p class="rest muted">{t.dup.morePairs(i18n.number(results.morePairs), results.morePairs === 1)}</p>{/if}

<style>
  li { border-bottom: 1px solid var(--line); }
  .head { display: grid; grid-template-columns: 16px minmax(0, 1fr) max-content; align-items: start; gap: 0 10px; width: 100%; padding: 8px 8px 8px 4px; border: 0; background: none; text-align: left; }
  .head:hover { background: var(--wash-weak); }
  .head[aria-expanded='true'] { background: var(--wash); }
  .head:focus-visible { outline-offset: -2px; }
  .twist { display: grid; place-items: center; height: 20px; color: var(--ink-2); }
  .twist :global(svg) { transition: rotate 120ms ease-out; }
  .twist.open :global(svg) { rotate: 90deg; }
  .sides { display: grid; gap: 2px; min-width: 0; }
  .side { display: flex; align-items: center; gap: 8px; min-width: 0; line-height: 20px; }
  .side :global(svg) { width: 18px; color: var(--ink-2); }
  .letter { flex: none; width: 18px; height: 18px; border: 1px solid var(--line-2); border-radius: 2px; background: var(--raised); font-size: 11px; font-weight: 600; line-height: 16px; text-align: center; color: var(--ink-2); }
  b { font-weight: 600; }
  .where { margin-left: 8px; font-size: 12px; }
  .note { display: flex; flex-wrap: wrap; gap: 0 14px; padding-left: 26px; font-size: 12px; color: var(--ink-2); }
  .tag { display: inline-flex; align-items: center; gap: 4px; color: var(--full-ink); }
  .figures { display: grid; text-align: right; line-height: 20px; }
  .figures .muted { font-size: 12px; }

  .detail { padding: 12px 8px 14px 30px; background: var(--wash-weak); }
  fieldset { display: grid; gap: 2px; margin: 0; padding: 0; border: 0; }
  legend { padding: 0 0 6px; font-weight: 600; }
  .choice { display: flex; align-items: flex-start; gap: 8px; }
  .choice label { flex: 1; min-width: 0; display: flex; align-items: flex-start; gap: 8px; padding: 3px 0; }
  .choice input { margin: 2px 0 0; accent-color: var(--accent); }
  .off { color: var(--ink-2); }
  .path { overflow-wrap: anywhere; }
  small { display: block; font-size: 12px; color: var(--ink-2); }
  .go { display: flex; align-items: center; gap: 12px; margin: 10px 0 14px; }

  .files { border: 1px solid var(--line); background: var(--surface); }
  .row { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 76px; align-items: center; gap: 12px; height: 26px; padding: 0 10px; }
  .row + .row { border-top: 1px solid var(--line); }
  .top { font-size: 12px; font-weight: 600; color: var(--ink-2); }
  .top span::first-letter { text-transform: uppercase; }
  .cell { display: flex; min-width: 0; }
  .file { max-width: 100%; padding: 0; border: 0; background: none; text-align: left; }
  .file:hover { color: var(--accent); text-decoration: underline; text-underline-offset: 3px; }
  .goes .file { color: var(--ink-3); }
  .size { text-align: right; white-space: nowrap; }
  .more { display: flex; gap: 12px; padding-top: 6px; font-size: 12px; }
  .rest { padding: 12px 4px; }
</style>
