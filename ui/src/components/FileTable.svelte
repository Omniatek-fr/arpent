<script lang="ts">
  import { untrack } from 'svelte';
  import { i18n } from '../lib/i18n/index.svelte';
  import { parentOf, shown } from '../lib/paths';
  import { here, openItem, placeName, rename } from '../lib/state/actions.svelte';
  import { app } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { explorer, weight, type Rest, type Row, type SortKey } from '../lib/state/explorer.svelte';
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
  const to = $derived(Math.min(explorer.lines.length, Math.ceil((top + height) / ROW) + MARGIN));
  const window_ = $derived(explorer.lines.slice(from, to).map((line, i) => ({ line, index: from + i })));
  const cutNames = $derived(
    new Set(app.clipboard?.operation === 'move' ? app.clipboard.items.filter((i) => i.target.location === explorer.location).map((i) => i.target.path) : []),
  );
  /** The folder that holds the item picked in a panel. */
  const holds = $derived(explorer.picked && explorer.holderOf(explorer.picked.target.path));

  // Deep levels take narrower steps, so that a name always keeps half of its column.
  const STEP = 18;
  let nameWidth = $state(300);
  const deepest = $derived(explorer.tree ? explorer.lines.reduce((a, l) => Math.max(a, l.depth), 0) : 0);
  const step = $derived(deepest ? Math.max(4, Math.min(STEP, Math.floor((nameWidth * 0.45) / deepest))) : STEP);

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

  /** Size of the hidden items; a sum that misses a folder says so. */
  const restSize = (r: Rest) => (r.size === null ? '–' : r.exact ? i18n.bytes(r.size) : i18n.atLeast(r.size));

  // --- Mouse ---
  function press(e: PointerEvent, row: Row) {
    const { id } = row;
    const on = e.target as HTMLElement;
    if (on.closest('input')) return;
    // The arrow only opens; any other button on it is meant for the row.
    if (e.button === 0 && explorer.canOpen(row) && on.closest('.twist')) return;
    const kept = explorer.selection.has(id);
    if (e.button === 2) {
      if (!kept) explorer.selectOnly(id);
      return;
    }
    if (e.button !== 0) return;
    if (e.shiftKey) explorer.selectTo(id);
    else if (e.ctrlKey || e.metaKey) return explorer.toggle(id);
    else if (!kept || explorer.selection.size === 1) explorer.selectOnly(id);
    else {
      // One of several selected rows: maybe the start of a drag. Alone on release.
      addEventListener('pointerup', () => !drag.items && explorer.selectOnly(id), { once: true, capture: true });
    }
    drag.arm(e, () => explorer.items);
  }

  function toggleOpen(row: Row) {
    if (explorer.isOpen(row)) explorer.collapse(row.path);
    else void explorer.expand(row.path);
  }

  // --- Keyboard ---
  let typed = '';
  let typedAt = 0;
  function onkeydown(e: KeyboardEvent) {
    if (e.target !== grid || e.altKey) return;
    const { lines } = explorer;
    const command = e.ctrlKey || e.metaKey;
    const at = explorer.indexOf(explorer.focused);
    const page = Math.max(1, Math.floor((grid.clientHeight - HEAD) / ROW) - 1);
    const next: Record<string, number> = {
      ArrowDown: at + 1, ArrowUp: at < 0 ? 0 : at - 1, PageDown: at + page, PageUp: at - page, Home: 0, End: lines.length - 1,
    };
    const typing = e.timeStamp - typedAt < 900;
    if (e.key in next) {
      const aim = Math.min(lines.length - 1, Math.max(0, next[e.key]!));
      // The notes are passed over, in the direction of the key; at the very end, the row before them.
      const way = aim < at ? -1 : 1;
      const find = (d: number) => {
        for (let i = aim; i >= 0 && i < lines.length; i += d) if (lines[i]!.entry) return lines[i];
      };
      const line = find(way) ?? find(-way);
      if (!line) return;
      if (e.shiftKey) explorer.selectTo(line.id);
      else if (command) explorer.focused = line.id;
      else explorer.selectOnly(line.id);
    } else if (explorer.tree && !command && !e.shiftKey && branchKey(e.key, explorer.rowOf(explorer.focused), typing)) {
      // Done.
    } else if (e.key === 'Enter') {
      const row = explorer.rowOf(explorer.focused);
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
  /** Keys that open and close the folders of the tree. */
  function branchKey(key: string, row: Row | undefined, typing: boolean): boolean {
    const arrow = key === 'ArrowRight' || key === 'ArrowLeft';
    if (!arrow && (typing || (key !== '+' && key !== '-'))) return false;
    if (!row) return arrow;
    const open = explorer.isOpen(row);
    if (key === 'ArrowRight' || key === '+') {
      if (!open && explorer.canOpen(row)) toggleOpen(row);
      else if (open && arrow) {
        const inside = explorer.lines[explorer.indexOf(row.id) + 1];
        if (inside?.entry && inside.depth > row.depth) explorer.selectOnly(inside.id);
      }
    } else if (open) toggleOpen(row);
    else if (arrow && row.depth) explorer.selectOnly(parentOf(row.path));
    return true;
  }
  function jump(prefix: string, start: number) {
    const { lines } = explorer;
    const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
    const wanted = plain(prefix);
    for (let i = 0; i < lines.length; i++) {
      const line = lines[(start + i) % lines.length]!;
      if (line.entry && plain(line.entry.name.slice(0, prefix.length + 4)).startsWith(wanted)) return explorer.selectOnly(line.id);
    }
  }

  // --- Rename ---
  function edit(node: HTMLInputElement) {
    const entry = explorer.rowOf(explorer.renaming)!.entry;
    const { name } = entry;
    app.hold = true;
    node.value = name;
    node.focus();
    const dot = name.lastIndexOf('.');
    node.setSelectionRange(0, dot > 0 && entry.kind !== 'dir' ? dot : name.length);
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

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class={['grid', { blank: explorer.focused === null, tree: explorer.tree }]} role={explorer.tree ? 'treegrid' : 'grid'} tabindex="0" aria-label={placeName(here())} aria-rowcount={explorer.lines.length + 1} aria-multiselectable="true"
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
      <div class={key} role="columnheader" bind:clientWidth={null, (w) => key === 'name' && (nameWidth = w ?? 0)} aria-sort={explorer.sort.key === key ? (explorer.sort.down ? 'descending' : 'ascending') : 'none'}>
        <button onclick={() => sortBy(key)}>{label}{#if explorer.sort.key === key}<span class={['order', { down: explorer.sort.down }]}><Icon name="up" size={10} /></span>{/if}</button>
      </div>
    {/each}
  </div>
  {#if explorer.loading}
    <p class="message muted" role="status">{t.loading}</p>
  {:else if !explorer.lines.length}
    <div class="message muted">
      {#if explorer.hiddenCount}
        <p>{t.emptyHidden(explorer.hiddenCount, explorer.rest?.size != null ? restSize(explorer.rest) : undefined)}</p>
        <button class="link" onclick={() => app.change({ showHidden: true })}>{t.showHidden}</button>
      {:else}<p>{t.emptyFolder}</p>{/if}
    </div>
  {/if}
  <div class="rows" role="presentation" style:height="{explorer.lines.length * ROW}px" style:--step="{step}px">
    {#each window_ as { line, index } (line.id)}
      {#if line.entry}
        {const e = $derived(line.entry)}
        {const dir = $derived(e.kind === 'dir')}
        {const size = $derived(weight(e))}
        {const open = $derived(explorer.isOpen(line))}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          id="row-{index}" role="row" tabindex="-1" aria-rowindex={index + 2} aria-selected={explorer.selection.has(line.id)}
          aria-level={explorer.tree ? line.depth + 1 : undefined} aria-expanded={explorer.tree && explorer.canOpen(line) ? open : undefined} aria-busy={explorer.isReading(line) || undefined}
          class={['line row', { focused: explorer.focused === line.id, holds: holds === line.path, faint: e.hidden || !e.addressable || cutNames.has(line.path), drop: dir && drag.over(explorer.location, line.path) }]}
          data-focused={explorer.focused === line.id ? '' : undefined}
          data-drop={dir ? explorer.location : undefined} data-path={dir ? line.path : undefined}
          style:transform="translateY({index * ROW}px)"
          onpointerdown={(p) => press(p, line)}
          onmousedown={(m) => {
            // The table keeps the keyboard, not the row.
            if (m.target instanceof HTMLInputElement) return;
            m.preventDefault();
            grid.focus({ preventScroll: true });
          }}
          ondblclick={(m) => !(m.target as HTMLElement).closest(explorer.canOpen(line) ? 'input, .twist' : 'input') && openItem(explorer.itemOf(line))}
        >
          <div class="name-cell" role="gridcell" title={e.addressable ? shown(e.name) : t.notAddressable}>
            {#if explorer.tree}
              {#if line.depth}<span class="guides" style:width="calc({line.depth} * var(--step))"></span>{/if}
              {#if explorer.canOpen(line)}
                <!-- The keyboard has the arrow keys, and the row says whether it is open. -->
                <span class={['twist', { open }]} aria-hidden="true" title={open ? t.treeClose : t.treeOpen} onclick={() => toggleOpen(line)}><Icon name="right" size={12} /></span>
              {:else}<span class="twist"></span>{/if}
            {/if}
            <Icon name={dir ? 'folder' : e.kind === 'symlink' ? 'link' : 'file'} />
            {#if explorer.renaming === line.id}
              <input class="field" aria-label={t.rename} spellcheck="false" autocomplete="off" {@attach edit} onkeydown={editKeys} onblur={(b) => explorer.renaming === line.id && rename(line, b.currentTarget.value.trim())} />
            {:else}
              <span class="cut name">{shown(e.name)}</span>
              {#if e.kind === 'symlink'}<span class="muted">{t.link.toLowerCase()}</span>{/if}
            {/if}
          </div>
          <div class="size" role="gridcell">
            <span class="part">{#if line.share}<span style:width="{line.share * 100}%"></span>{/if}</span>
            <span class="number">{size === null ? '–' : i18n.bytes(size)}</span>
          </div>
          <div class="files" role="gridcell">{dir ? (e.files === null ? '–' : i18n.number(e.files)) : ''}</div>
          <div class="modified" role="gridcell">{e.modified === null ? '' : i18n.date(e.modified)}</div>
        </div>
      {:else}
        {#if line.why === 'hidden'}
        {const r = $derived(line.rest!)}
        <div
          class="note line" role="row" tabindex="-1" aria-rowindex={index + 2} aria-level={explorer.tree ? line.depth + 1 : undefined} style:transform="translateY({index * ROW}px)"
        >
          <div class="name-cell muted" role="gridcell">
            {#if explorer.tree}<span class="guides" style:width="calc({line.depth} * var(--step))"></span><span class="twist"></span>{/if}
            <span class="cut">{t.hiddenItems(i18n.number(r.count), r.count === 1)}</span>
            <button class="link" title="{t.showHidden} (Ctrl+H)" onclick={() => app.change({ showHidden: true })}>{t.showShort}</button>
          </div>
          <div class="size muted" role="gridcell">
            <span class="part">{#if r.share}<span style:width="{r.share * 100}%"></span>{/if}</span>
            <span class="number">{restSize(r)}</span>
          </div>
          <div class="files" role="gridcell">{r.files === null ? '–' : i18n.number(r.files)}</div>
          <div class="modified" role="gridcell"></div>
        </div>
        {:else}
        <div
          class="note" role="row" tabindex="-1" aria-rowindex={index + 2} aria-level={line.depth + 1} style:transform="translateY({index * ROW}px)"
          onpointerdown={(p) => !(p.target as HTMLElement).closest('button') && explorer.selectOnly(line.path)}
        >
          <div class="name-cell muted" role="gridcell">
            <span class="guides" style:width="calc({line.depth} * var(--step))"></span><span class="twist"></span>
            {#if line.why === 'reading'}<span>{t.treeReading}</span>
            {:else if line.why === 'empty'}<span class="cut">{line.rest ? t.emptyHidden(line.rest.count, line.rest.size === null ? undefined : restSize(line.rest)) : t.treeEmpty}</span>
            {:else}
              <Icon name="warning" size={14} />
              <span class="cut" title={line.why.detail}>{t.errors[line.why.code]}</span>
              <button class="link" tabindex="-1" onclick={() => explorer.expand(line.path)}>{t.retry}</button>
            {/if}
          </div>
        </div>
        {/if}
      {/if}
    {/each}
  </div>
</div>

<style>
  .grid { position: relative; height: 100%; overflow: auto; overflow-x: hidden; container-type: inline-size; contain: strict; }
  .grid:focus-visible { outline: none; }
  .grid.blank:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .line { display: grid; grid-template-columns: minmax(120px, 1fr) 170px 76px 142px; align-items: center; height: 28px; }
  /* The names need more room in the tree. */
  .tree .line { grid-template-columns: minmax(120px, 1fr) 144px 70px 142px; }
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
  .note { position: absolute; inset: 0 0 auto; display: flex; align-items: center; height: 28px; padding-right: 12px; border: 1px solid transparent; }
  .note.line { display: grid; padding-right: 0; }
  .note .link { flex: none; }
  .note .name-cell :global(svg) { color: var(--danger); }
  .guides { flex: none; align-self: stretch; margin: -1px -8px -1px 0; background: repeating-linear-gradient(90deg, transparent 0 7px, var(--line) 7px 8px, transparent 8px var(--step)); }
  .twist { flex: none; display: grid; place-items: center; width: 18px; height: 26px; margin: 0 -6px 0 -2px; border-radius: var(--radius); }
  .twist:not(:empty):hover { background: var(--line); }
  .twist :global(svg) { transition: rotate 120ms ease-out; }
  .twist.open :global(svg) { rotate: 90deg; }
  .row:hover { background: var(--hover); }
  .row[aria-selected='true'] { background: var(--wash); }
  .holds { background: var(--wash-weak); box-shadow: inset 0 0 0 1px var(--line-2); }
  .grid:focus-visible .focused { border-color: var(--accent); }
  .row.drop { background: var(--wash); border-color: var(--accent); }
  .faint .name-cell { opacity: 0.68; }
  .name-cell { display: flex; align-self: stretch; align-items: center; gap: 8px; min-width: 0; padding-left: 13px; }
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
    .line, .tree .line { grid-template-columns: minmax(110px, 1fr) 144px 142px; }
    .files { display: none; }
  }
  @container (max-width: 400px) {
    .line, .tree .line { grid-template-columns: minmax(100px, 1fr) 120px; }
    .modified { display: none; }
  }
</style>
