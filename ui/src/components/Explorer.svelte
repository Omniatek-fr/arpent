<script lang="ts">
  import { untrack } from 'svelte';
  import { i18n } from '../lib/i18n/index.svelte';
  import { parentOf, shown } from '../lib/paths';
  import {
    allowed, askCompress, askDelete, here, newFolder, openItem, paste, placeName, startRename, toClipboard,
  } from '../lib/state/actions.svelte';
  import { api } from '../lib/backend';
  import { app } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { duplicates, isAside, usable } from '../lib/state/duplicates.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import { menu, type MenuEntry } from '../lib/state/menu.svelte';
  import ErrorText from './ErrorText.svelte';
  import FileTable from './FileTable.svelte';
  import Icon from './Icon.svelte';
  import Insight from './Insight.svelte';

  let { location, path }: { location: string; path: string } = $props();
  const t = $derived(i18n.t);
  const place = $derived(app.location(location));
  const server = $derived(app.serverOf(location));
  const crumbs = $derived(path.split('/').filter(Boolean).map((name, i, all) => ({ name, path: all.slice(0, i + 1).join('/') })));

  $effect(() => {
    const target = [location, path] as const;
    // Opening reads and writes the state of the explorer: only the address counts here.
    untrack(() => void explorer.open(...target));
  });

  // --- The two panes ---
  let width = $state(1200);
  let height = $state(700);
  let panel = $state(true);
  let ratio = $state(0.54);
  let ratioStacked = $state(0.45);
  const stacked = $derived(width < 860);
  const share = $derived(stacked ? ratioStacked : ratio);
  const setShare = (v: number) => {
    const size = stacked ? height : width;
    const least = Math.min(0.45, (stacked ? 150 : 320) / size);
    const kept = Math.min(1 - least, Math.max(least, v));
    if (stacked) ratioStacked = kept;
    else ratio = kept;
  };
  let panes: HTMLElement;
  function resize(e: PointerEvent) {
    const handle = e.currentTarget as HTMLElement;
    handle.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => {
      const box = panes.getBoundingClientRect();
      setShare(stacked ? (m.clientY - box.top) / box.height : (m.clientX - box.left) / box.width);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('lostpointercapture', () => handle.removeEventListener('pointermove', move), { once: true });
  }
  function resizeKeys(e: KeyboardEvent) {
    const step = { ArrowLeft: -0.03, ArrowUp: -0.03, ArrowRight: 0.03, ArrowDown: 0.03 }[e.key];
    if (!step) return;
    e.preventDefault();
    e.stopPropagation();
    setShare(share + step);
  }

  const goUp = () => path && app.go({ screen: 'explorer', location, path: parentOf(path) });

  /** Names the destination when it is not the open folder. */
  const createLabel = $derived(allowed.into.path === path ? t.newFolder : t.newFolderIn(placeName(allowed.into)));
  const pasteLabel = $derived(allowed.pasteInto.path === path ? t.paste : t.pasteInto(placeName(allowed.pasteInto)));

  function openMenu(x: number, y: number) {
    const [item] = explorer.items;
    const entries: MenuEntry[] = [];
    if (item) {
      entries.push({ label: t.open, icon: item.kind === 'dir' ? 'folder' : 'external', keys: '↵', disabled: !allowed.open, run: () => openItem(item) });
      if (explorer.picked) entries.push({ label: t.showInFolder, icon: 'folder', run: () => explorer.show(item.target.location, item.target.path) });
    }
    if (place && place.kind !== 'smb' && explorer.chosen.length < 2) {
      const target = item?.target ?? here();
      entries.push({ label: t.showInSystem, icon: 'external', disabled: item && !item.addressable, run: () => app.attempt(() => api.revealInSystem(target)) });
    }
    if (item) {
      entries.push(
        null,
        { label: t.copy, icon: 'copy', keys: 'Ctrl+C', disabled: !allowed.copy, run: () => toClipboard('copy') },
        { label: t.cut, icon: 'cut', keys: 'Ctrl+X', disabled: !allowed.cut, run: () => toClipboard('move') },
      );
    } else entries.push(null);
    entries.push({ label: pasteLabel, icon: 'paste', keys: 'Ctrl+V', disabled: !allowed.paste, run: () => paste() });
    if (item) {
      entries.push(
        null,
        { label: t.rename, icon: 'rename', keys: 'F2', disabled: !allowed.rename, run: startRename },
        { label: t.compressMore, icon: 'archive', disabled: !allowed.compress, run: askCompress },
      );
    }
    // For the selected folders, or for the open one when nothing is selected.
    const onlyFolders = explorer.items.every((i) => i.kind === 'dir' && i.addressable);
    const folders = (item ? explorer.items.map((i) => i.target) : [here()]).filter((f) => !isAside(f));
    if (onlyFolders && folders.length)
      entries.push({ label: t.dup.here, icon: 'duplicates', disabled: !usable(place) || !!explorer.error, run: () => duplicates.find(folders) });
    entries.push({ label: createLabel, icon: 'folderPlus', keys: 'Ctrl+Shift+N', disabled: !allowed.create, run: newFolder });
    if (item) {
      entries.push(null, { label: t.delete, icon: 'trash', keys: i18n.lang === 'fr' ? 'Suppr' : 'Del', danger: true, disabled: !allowed.remove, run: () => askDelete() });
      if (place?.trash) entries.push({ label: t.deleteForeverLink, icon: 'trash', keys: t.keyForever, danger: true, disabled: !allowed.remove, run: () => askDelete(true) });
    }
    menu.open(x, y, entries);
  }

  function onkeydown(e: KeyboardEvent) {
    if (app.dialog || menu.current || e.defaultPrevented) return;
    if (e.target instanceof HTMLInputElement) return;
    const command = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (command && e.shiftKey && key === 'n') void newFolder();
    else if (command && !e.shiftKey && key === 'c') toClipboard('copy');
    else if (command && !e.shiftKey && key === 'x') toClipboard('move');
    else if (command && !e.shiftKey && key === 'v') paste();
    else if (command && !e.shiftKey && key === 'a') explorer.selectAll();
    else if (command && !e.shiftKey && key === 'h') void app.change({ showHidden: !app.settings.showHidden });
    else if (e.key === 'Delete') askDelete(e.shiftKey);
    else if (e.key === 'F2') startRename();
    else if (e.key === 'F5' || (command && key === 'r')) explorer.refresh();
    else if (e.key === 'Backspace' || (e.altKey && e.key === 'ArrowUp')) goUp();
    else if (e.key === 'Escape') explorer.clear();
    else if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
      const row = document.querySelector('.explorer [data-focused]') ?? document.querySelector('.explorer .panes');
      const box = row!.getBoundingClientRect();
      openMenu(box.left + 40, box.top + 24);
    } else return;
    e.preventDefault();
  }

  const selectedSize = $derived(explorer.items.reduce<number | null>((a, i) => (a === null || i.size === null ? null : a + i.size), 0));
</script>

<svelte:window {onkeydown} />

<div class="explorer">
  <div class="path">
    <button class="tool" disabled={!app.canGoBack} aria-label={t.back} title="{t.back} (Alt+←)" onclick={() => app.back()}><Icon name="back" /></button>
    <button class="tool" disabled={!app.canGoForward} aria-label={t.forward} title="{t.forward} (Alt+→)" onclick={() => app.forward()}><Icon name="forward" /></button>
    <button class="tool" disabled={!path} aria-label={t.up} title="{t.up} (Alt+↑)" onclick={goUp}><Icon name="up" /></button>
    <nav aria-label={t.path}>
      <ol>
        {#if server}<li class="host cut name">{shown(server.name)}</li>{/if}
        <li>
          {#if server}<Icon name="right" size={10} />{/if}
          <button class={['crumb cut name', { drop: drag.over(location) }]} data-drop={location} aria-current={path ? undefined : 'location'} onclick={() => app.go({ screen: 'explorer', location, path: '' })}>{shown(place?.label ?? location)}</button>
        </li>
        {#each crumbs as c, i (c.path)}
          <li>
            <Icon name="right" size={10} />
            <button
              class={['crumb cut name', { drop: drag.over(location, c.path) }]} data-drop={location} data-path={c.path} title={shown(c.name)}
              aria-current={i === crumbs.length - 1 ? 'location' : undefined} onclick={() => app.go({ screen: 'explorer', location, path: c.path })}
            >{shown(c.name)}</button>
          </li>
        {/each}
      </ol>
    </nav>
    {#if place?.readOnly}<span class="tag"><Icon name="lock" size={12} />{t.readOnly}</span>{/if}
    {#if place?.space}<span class="muted free">{t.freeOnly(i18n.bytes(place.space.free))}</span>{/if}
    <button class="tool" aria-label={t.refresh} title="{t.refresh} (F5)" onclick={() => explorer.refresh()}><Icon name="refresh" /></button>
  </div>

  <div class="bar" role="toolbar" aria-label={t.actions}>
    <button class="tool" title="{createLabel} (Ctrl+Shift+N)" aria-label={createLabel} disabled={!allowed.create} onclick={newFolder}><Icon name="folderPlus" /><span class="wide">{t.newFolder}</span></button>
    <i></i>
    <button class="tool" title="{t.copy} (Ctrl+C)" aria-label={t.copy} disabled={!allowed.copy} onclick={() => toClipboard('copy')}><Icon name="copy" /></button>
    <button class="tool" title="{t.cut} (Ctrl+X)" aria-label={t.cut} disabled={!allowed.cut} onclick={() => toClipboard('move')}><Icon name="cut" /></button>
    <button class="tool" title="{pasteLabel} (Ctrl+V)" aria-label={pasteLabel} disabled={!allowed.paste} onclick={() => paste()}><Icon name="paste" /></button>
    <button class="tool" title="{t.rename} (F2)" aria-label={t.rename} disabled={!allowed.rename} onclick={startRename}><Icon name="rename" /></button>
    <button class="tool" title={t.delete} aria-label={t.delete} disabled={!allowed.remove} onclick={() => askDelete()}><Icon name="trash" /></button>
    <i></i>
    <button class="tool" title={t.compress} disabled={!allowed.compress} onclick={askCompress}><Icon name="archive" /><span>{t.compress}</span></button>
    <span class="end"></span>
    {#if explorer.tree}
      <button class="tool" title={t.collapseAll} aria-label={t.collapseAll} disabled={!explorer.opened.size} onclick={() => explorer.collapseAll()}><Icon name="collapse" /></button>
    {/if}
    <div class="modes" role="group" aria-label={t.viewMode}>
      <button aria-pressed={!explorer.tree} aria-label={t.viewList} title={t.listHint} onclick={() => explorer.setTree(false)}><Icon name="list" size={14} /><span class="roomy">{t.viewList}</span></button>
      <button aria-pressed={explorer.tree} aria-label={t.viewTree} title={t.treeHint} onclick={() => explorer.setTree(true)}><Icon name="tree" size={14} /><span class="roomy">{t.viewTree}</span></button>
    </div>
    <button class="tool" aria-pressed={panel} aria-label={t.panel} title={panel ? t.panelHide : t.panelShow} onclick={() => (panel = !panel)}><Icon name="map" /><span class="wide">{t.panel}</span></button>
  </div>

  <div class={['panes', { stacked }]} bind:clientWidth={width} bind:clientHeight={height} bind:this={panes}>
    <div class="pane" style:flex-basis={panel ? `${share * 100}%` : '100%'}>
      {#if explorer.error}
        <div class="message">
          <ErrorText error={explorer.error} />
          {#if server && (explorer.error.code === 'authRequired' || (explorer.error.code === 'accessDenied' && server.access === 'guest'))}
            <button class="btn primary" onclick={() => app.open({ kind: 'login', server, then: () => explorer.refresh() })}>{t.signIn}</button>
          {:else}
            <button class="btn" onclick={() => (server && server.state !== 'connected' ? app.connect(server, () => explorer.refresh()) : explorer.refresh())}>{t.retry}</button>
          {/if}
        </div>
      {:else}
        <FileTable {openMenu} />
      {/if}
    </div>
    {#if panel}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
      <div
        class="split" role="separator" tabindex="0" aria-label={t.resize} aria-orientation={stacked ? 'horizontal' : 'vertical'}
        aria-valuenow={Math.round(share * 100)} aria-valuemin="0" aria-valuemax="100"
        onpointerdown={resize} onkeydown={resizeKeys} ondblclick={() => setShare(0.5)}
      ></div>
      <div class="pane insight"><Insight {openMenu} /></div>
    {/if}
  </div>

  <div class="status">
    {#if explorer.picked}
      <span class="cut name">{shown(explorer.picked.target.path)}</span>
      {#if explorer.picked.size !== null}<span>{i18n.bytes(explorer.picked.size)}</span>{/if}
    {:else if !explorer.error && !explorer.loading}
      <span>{t.itemCount(i18n.number(explorer.visible.length), explorer.visible.length === 1)}{explorer.hiddenCount ? `, ${t.hiddenShort(i18n.number(explorer.hiddenCount), explorer.hiddenCount === 1)}` : ''}</span>
      {#if explorer.chosen.length}
        <span>{t.selectedCount(i18n.number(explorer.chosen.length), explorer.chosen.length === 1)}{selectedSize !== null ? `, ${i18n.bytes(selectedSize)}` : ''}</span>
      {/if}
    {/if}
  </div>
</div>

<style>
  .explorer { height: 100%; display: flex; flex-direction: column; container-type: inline-size; }
  .path { display: flex; align-items: center; gap: 2px; height: 44px; padding: 0 8px; flex: none; }
  .path nav { flex: 1; min-width: 0; margin: 0 8px 0 6px; }
  ol { display: flex; align-items: center; min-width: 0; }
  li { display: flex; align-items: center; min-width: 0; flex: 0 1 auto; }
  li :global(svg) { color: var(--ink-3); margin: 0 1px; }
  li:last-child { flex-shrink: 0.3; }
  .host { padding: 0 6px; color: var(--ink-2); }
  .crumb { height: 26px; padding: 0 6px; border: 1px solid transparent; border-radius: var(--radius); background: none; }
  .crumb:hover { background: var(--hover); }
  .crumb[aria-current] { font-weight: 600; }
  .crumb.drop { background: var(--wash); border-color: var(--accent); }
  .free { white-space: nowrap; margin-right: 6px; }
  .tag { display: flex; align-items: center; gap: 4px; margin-right: 10px; white-space: nowrap; color: var(--ink-2); }
  .bar { display: flex; align-items: center; gap: 2px; height: 36px; padding: 0 8px; border-block: 1px solid var(--line); background: var(--plane); flex: none; }
  .bar i { width: 1px; height: 16px; margin: 0 6px; background: var(--line-2); }
  .end { margin-left: auto; }
  .panes { flex: 1; min-height: 0; display: flex; }
  .stacked { flex-direction: column; }
  .pane { min-width: 0; min-height: 0; flex: 0 0 auto; overflow: hidden; }
  .insight { flex: 1 1 0; }
  .split { flex: none; position: relative; width: 5px; border-left: 1px solid var(--line-2); cursor: col-resize; touch-action: none; }
  .stacked .split { width: auto; height: 5px; border: 0; border-top: 1px solid var(--line-2); cursor: row-resize; }
  .split:hover { background: var(--wash); }
  .split:focus-visible { outline: none; background: var(--accent); }
  .message { display: grid; justify-items: start; gap: 12px; padding: 32px 24px; }
  .status { display: flex; gap: 16px; align-items: center; height: 26px; padding: 0 14px; border-top: 1px solid var(--line); font-size: 12px; color: var(--ink-2); flex: none; white-space: nowrap; }
  .modes { display: flex; height: 26px; margin-inline: 4px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--surface); }
  .modes button { display: flex; align-items: center; gap: 6px; padding: 0 9px; border: 0; background: none; color: var(--ink-2); white-space: nowrap; }
  .modes button + button { border-left: 1px solid var(--line-2); }
  .modes button:hover { background: var(--hover); color: var(--ink); }
  .modes [aria-pressed='true'] { background: var(--wash); color: var(--ink); font-weight: 600; }
  @container (max-width: 720px) { .wide, .free { display: none; } }
  @container (max-width: 540px) { .roomy { display: none; } }
</style>
