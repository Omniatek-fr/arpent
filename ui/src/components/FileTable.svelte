<script lang="ts">
  import { untrack } from 'svelte';
  import type { Entry } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { join, shown } from '../lib/paths';
  import { here, openItem, placeName, rename } from '../lib/state/actions.svelte';
  import { app } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { explorer, weight, type SortKey } from '../lib/state/explorer.svelte';
  import Icon from './Icon.svelte';

  let { openMenu }: { openMenu: (x: number, y: number) => void } = $props();
  const t = $derived(i18n.t);

  // Only the rows in view exist in the page: a folder may hold 100 000 of them.
  const ROW = 28;
  const HEAD = 28;
  const MARGIN = 8;
  let grid: HTMLElement;
  let top = $state(0);
  let height = $state(600);
  const from = $derived(Math.max(0, Math.floor(top / ROW) - MARGIN));
  const to = $derived(Math.min(explorer.rows.length, Math.ceil((top + height) / ROW) + MARGIN));
  const window_ = $derived(explorer.rows.slice(from, to).map((entry, i) => ({ entry, index: from + i })));
  const cutNames = $derived(
    new Set(app.clipboard?.operation === 'move' ? app.clipboard.items.filter((i) => i.target.location === explorer.location).map((i) => i.target.path) : []),
  );
  /** The folder that holds the item picked in a panel. */
  const holds = $derived(explorer.picked?.target.path.slice(explorer.path ? explorer.path.length + 1 : 0).split('/')[0]);

  function reveal(index: number) {
    if (index < 0) return;
    const y = index * ROW;
    const room = grid.clientHeight - HEAD;
    if (y < grid.scrollTop) grid.scrollTop = y;
    else if (y + ROW > grid.scrollTop + room) grid.scrollTop = y + ROW - room;
  }
  $effect(() => {
    void explorer.path;
    void explorer.location;
    grid.scrollTop = 0;
  });
  $effect(() => {
    void explorer.focused;
    void explorer.version;
    void explorer.sort;
    untrack(() => reveal(explorer.indexOf(explorer.focused)));
  });
  // Keys work without a click first, unless the user is elsewhere.
  $effect(() => {
    void explorer.path;
    if (document.activeElement === document.body) grid.focus({ preventScroll: true });
  });

  const columns = $derived<[SortKey, string][]>([['name', t.name], ['size', t.size], ['files', t.files], ['modified', t.modified]]);
  function sortBy(key: SortKey) {
    const { sort } = explorer;
    explorer.sort = { key, down: sort.key === key ? !sort.down : key !== 'name' };
  }

  // --- Mouse ---
  function press(e: PointerEvent, entry: Entry) {
    if ((e.target as HTMLElement).closest('input')) return;
    const kept = explorer.selection.has(entry.name);
    if (e.button === 2) {
      if (!kept) explorer.selectOnly(entry.name);
      return;
    }
    if (e.button !== 0) return;
    if (e.shiftKey) explorer.selectTo(entry.name);
    else if (e.ctrlKey || e.metaKey) return explorer.toggle(entry.name);
    else if (!kept || explorer.selection.size === 1) explorer.selectOnly(entry.name);
    else {
      // One of several selected rows: maybe the start of a drag. Alone on release.
      addEventListener('pointerup', () => !drag.items && explorer.selectOnly(entry.name), { once: true, capture: true });
    }
    drag.arm(e, () => explorer.items);
  }

  // --- Keyboard ---
  let typed = '';
  let typedAt = 0;
  function onkeydown(e: KeyboardEvent) {
    if (e.target !== grid || e.altKey) return;
    const { rows } = explorer;
    const command = e.ctrlKey || e.metaKey;
    const at = explorer.indexOf(explorer.focused);
    const page = Math.max(1, Math.floor((grid.clientHeight - HEAD) / ROW) - 1);
    const next: Record<string, number> = {
      ArrowDown: at + 1, ArrowUp: at < 0 ? 0 : at - 1, PageDown: at + page, PageUp: at - page, Home: 0, End: rows.length - 1,
    };
    const typing = e.timeStamp - typedAt < 900;
    if (e.key in next) {
      const row = rows[Math.min(rows.length - 1, Math.max(0, next[e.key]!))];
      if (!row) return;
      if (e.shiftKey) explorer.selectTo(row.name);
      else if (command) explorer.focused = row.name;
      else explorer.selectOnly(row.name);
    } else if (e.key === 'Enter') {
      const row = rows[at];
      if (row) void openItem(explorer.itemOf(row));
    } else if (e.key === ' ' && !typing) {
      if (explorer.focused !== null) explorer.toggle(explorer.focused);
    } else if (e.key.length === 1 && !command) {
      typed = typing ? typed + e.key : e.key;
      typedAt = e.timeStamp;
      // The same letter again goes to the next name that starts with it.
      const same = [...typed].every((c) => c === typed[0]);
      jump(same ? typed[0]! : typed, same ? at + 1 : Math.max(0, at));
    } else return;
    e.preventDefault();
  }
  function jump(prefix: string, start: number) {
    const { rows } = explorer;
    const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
    const wanted = plain(prefix);
    for (let i = 0; i < rows.length; i++) {
      const row = rows[(start + i) % rows.length]!;
      if (plain(row.name.slice(0, prefix.length + 4)).startsWith(wanted)) return explorer.selectOnly(row.name);
    }
  }

  // --- Rename ---
  function edit(node: HTMLInputElement) {
    const name = explorer.renaming!;
    app.hold = true;
    node.value = name;
    node.focus();
    const dot = name.lastIndexOf('.');
    const isDir = explorer.rows[explorer.indexOf(name)]?.kind === 'dir';
    node.setSelectionRange(0, dot > 0 && !isDir ? dot : name.length);
    return () => (app.hold = false);
  }
  function editKeys(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      // Leaving the field applies the name.
      grid.focus({ preventScroll: true });
    } else if (e.key === 'Escape') {
      explorer.renaming = null;
      grid.focus({ preventScroll: true });
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<div
  class={['grid', { blank: explorer.focused === null }]} role="grid" tabindex="0" aria-label={placeName(here())} aria-rowcount={explorer.rows.length + 1} aria-multiselectable="true"
  aria-activedescendant={explorer.indexOf(explorer.focused) >= from && explorer.indexOf(explorer.focused) < to ? `row-${explorer.indexOf(explorer.focused)}` : undefined}
  bind:this={grid} bind:clientHeight={height} onscroll={() => (top = grid.scrollTop)} {onkeydown}
  onpointerdown={(e) => { if (e.target === grid || (e.target as HTMLElement).classList.contains('rows')) explorer.clear(); }}
  oncontextmenu={(e) => {
    e.preventDefault();
    if ((e.target as HTMLElement).closest('input, .head')) return;
    openMenu(e.clientX, e.clientY);
  }}
>
  <div class="head line" role="row" aria-rowindex="1">
    {#each columns as [key, label] (key)}
      <div class={key} role="columnheader" aria-sort={explorer.sort.key === key ? (explorer.sort.down ? 'descending' : 'ascending') : 'none'}>
        <button onclick={() => sortBy(key)}>{label}{#if explorer.sort.key === key}<span class={['order', { down: explorer.sort.down }]}><Icon name="up" size={10} /></span>{/if}</button>
      </div>
    {/each}
  </div>
  {#if explorer.loading}
    <p class="message muted" role="status">{t.loading}</p>
  {:else if !explorer.rows.length}
    <div class="message muted">
      {#if explorer.hiddenCount}
        <p>{t.emptyHidden(explorer.hiddenCount)}</p>
        <button class="link" onclick={() => app.change({ showHidden: true })}>{t.showHidden}</button>
      {:else}<p>{t.emptyFolder}</p>{/if}
    </div>
  {/if}
  <div class="rows" role="presentation" style:height="{explorer.rows.length * ROW}px">
    <!-- Two names that the system cannot refer to may look the same. -->
    {#each window_ as { entry: e, index } (e.addressable ? e.name : `\0${index}`)}
      {const size = $derived(weight(e))}
      {const part = $derived(size !== null && explorer.weight ? size / explorer.weight : null)}
      {const path = $derived(join(explorer.path, e.name))}
      {const selected = $derived(explorer.selection.has(e.name))}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        id="row-{index}" role="row" tabindex="-1" aria-rowindex={index + 2} aria-selected={selected}
        class={['line row', { focused: explorer.focused === e.name, holds: holds === e.name, faint: e.hidden || !e.addressable || cutNames.has(path), drop: e.kind === 'dir' && drag.over(explorer.location, path) }]}
        data-focused={explorer.focused === e.name ? '' : undefined}
        data-drop={e.kind === 'dir' ? explorer.location : undefined} data-path={e.kind === 'dir' ? path : undefined}
        style:transform="translateY({index * ROW}px)"
        onpointerdown={(p) => press(p, e)}
        onmousedown={(m) => {
          // The table keeps the keyboard, not the row.
          if (m.target instanceof HTMLInputElement) return;
          m.preventDefault();
          grid.focus({ preventScroll: true });
        }}
        ondblclick={(m) => !(m.target instanceof HTMLInputElement) && openItem(explorer.itemOf(e))}
      >
        <div class="name-cell" role="gridcell" title={e.addressable ? shown(e.name) : t.notAddressable}>
          <Icon name={e.kind === 'dir' ? 'folder' : e.kind === 'symlink' ? 'link' : 'file'} />
          {#if explorer.renaming === e.name}
            <input class="field" aria-label={t.rename} spellcheck="false" autocomplete="off" {@attach edit} onkeydown={editKeys} onblur={(b) => explorer.renaming === e.name && rename(e.name, b.currentTarget.value.trim())} />
          {:else}
            <span class="cut name">{shown(e.name)}</span>
            {#if e.kind === 'symlink'}<span class="muted">{t.link.toLowerCase()}</span>{/if}
          {/if}
        </div>
        <div class="size" role="gridcell">
          <span class="part">{#if part}<span style:width="{part * 100}%"></span>{/if}</span>
          <span class="number">{size === null ? '–' : i18n.bytes(size)}</span>
        </div>
        <div class="files" role="gridcell">{e.kind === 'dir' ? (e.files === null ? '–' : i18n.number(e.files)) : ''}</div>
        <div class="modified" role="gridcell">{e.modified === null ? '' : i18n.date(e.modified)}</div>
      </div>
    {/each}
  </div>
</div>

<style>
  .grid { position: relative; height: 100%; overflow: auto; overflow-x: hidden; container-type: inline-size; contain: strict; }
  .grid:focus-visible { outline: none; }
  .grid.blank:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .line { display: grid; grid-template-columns: minmax(120px, 1fr) 170px 76px 142px; align-items: center; height: 28px; }
  .head { position: sticky; top: 0; z-index: 2; background: var(--surface); border-bottom: 1px solid var(--line-2); }
  .head button { display: flex; align-items: center; gap: 4px; width: 100%; height: 27px; padding: 0 12px; border: 0; background: none; font-size: 12px; color: var(--ink-2); }
  .head .name button { padding-left: 14px; }
  .head :not(.name) button { justify-content: flex-end; }
  .head .name button { justify-content: flex-start; }
  .head button:hover { color: var(--ink); background: var(--hover); }
  .head [aria-sort='ascending'] button, .head [aria-sort='descending'] button { color: var(--ink); font-weight: 600; }
  .head button:focus-visible { outline-offset: -2px; }
  .order.down { rotate: 180deg; }
  .rows { position: relative; min-height: calc(100% - 28px); }
  .message + .rows { min-height: 0; }
  .row { position: absolute; inset: 0 0 auto; border: 1px solid transparent; }
  .row:hover { background: var(--hover); }
  .row[aria-selected='true'] { background: var(--wash); }
  .holds { background: var(--wash-weak); box-shadow: inset 0 0 0 1px var(--line-2); }
  .grid:focus-visible .focused { border-color: var(--accent); }
  .row.drop { background: var(--wash); border-color: var(--accent); }
  .faint .name-cell { opacity: 0.68; }
  .name-cell { display: flex; align-items: center; gap: 8px; min-width: 0; padding-left: 13px; }
  .name-cell :global(svg) { color: var(--ink-2); }
  .name-cell .field { height: 24px; padding: 0 5px; }
  .size { display: flex; align-items: center; gap: 10px; padding-right: 12px; }
  .part { flex: 1; height: 8px; display: flex; justify-content: flex-end; }
  .part span { min-width: 1px; background: var(--gauge); opacity: 0.55; }
  .number { width: 72px; text-align: right; }
  .files, .modified { padding-right: 12px; text-align: right; color: var(--ink-2); white-space: nowrap; }
  .head > div { padding: 0; }
  .message { display: grid; justify-items: start; gap: 8px; padding: 24px 16px; }
  @container (max-width: 560px) {
    .line { grid-template-columns: minmax(110px, 1fr) 150px 142px; }
    .files { display: none; }
  }
  @container (max-width: 400px) {
    .line { grid-template-columns: minmax(100px, 1fr) 120px; }
    .modified { display: none; }
  }
</style>
