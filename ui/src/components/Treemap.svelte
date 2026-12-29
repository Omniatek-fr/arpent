<script lang="ts">
  import type { ApiError, Category, Tile } from '../lib/api';
  import { api, toApiError } from '../lib/backend';
  import { i18n } from '../lib/i18n/index.svelte';
  import { nameOf, parentOf, shown } from '../lib/paths';
  import { openItem } from '../lib/state/actions.svelte';
  import { app, type Item } from '../lib/state/app.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import Icon from './Icon.svelte';
  import ScanGap from './ScanGap.svelte';

  let { only = $bindable(), openMenu }: { only: Category | null; openMenu: (x: number, y: number) => void } = $props();
  const t = $derived(i18n.t);
  const ORDER: Category[] = ['video', 'image', 'audio', 'document', 'archive', 'diskImage', 'code', 'program', 'other'];

  let width = $state(0);
  let height = $state(0);
  let canvas = $state<HTMLCanvasElement>();
  let tiles = $state.raw<Tile[]>([]);
  let loaded = $state(false);
  let error = $state.raw<ApiError | null>(null);
  let hover = $state.raw<{ tile: Tile; x: number; y: number } | null>(null);

  let request = 0;
  let last = '';
  $effect(() => {
    const target = { location: explorer.location, path: explorer.path };
    const [w, h] = [Math.floor(width), Math.floor(height)];
    void explorer.version;
    void app.scans[target.location];
    if (w < 20 || h < 20 || !target.location) return;
    const mine = ++request;
    const key = `${target.location}\0${target.path}`;
    if (key !== last) {
      last = key;
      tiles = [];
      loaded = false;
      hover = null;
    }
    const timer = setTimeout(async () => {
      try {
        const answer = await api.treemap(target, w, h);
        if (mine !== request) return;
        // The folder itself, if it is part of the answer, is only the background.
        tiles = answer.filter((x) => x.grouped || x.path !== target.path);
        error = null;
      } catch (e) {
        if (mine !== request) return;
        tiles = [];
        error = toApiError(e);
      }
      loaded = true;
    }, 90);
    return () => clearTimeout(timer);
  });

  const present = $derived(new Set(tiles.filter((x) => x.kind !== 'dir' && !x.grouped).map((x) => x.category)));
  const whole = $derived.by(() => {
    const shallow = Math.min(...tiles.map((x) => x.depth));
    return tiles.reduce((a, x) => (x.depth === shallow ? a + x.size : a), 0);
  });

  // --- Drawing ---
  $effect(() => {
    void app.dark;
    const context = canvas?.getContext('2d');
    if (!canvas || !context) return;
    const ratio = devicePixelRatio || 1;
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    context.scale(ratio, ratio);
    // The theme attribute is set by an effect of the parent, which runs after this one.
    document.documentElement.dataset.theme = app.dark ? 'dark' : 'light';
    draw(context, tiles, only);
  });

  function draw(c: CanvasRenderingContext2D, all: Tile[], alone: Category | null) {
    const css = getComputedStyle(document.documentElement);
    const color = (name: string) => css.getPropertyValue(name).trim();
    const [plane, raised, line, ink, surface] = ['--plane', '--raised', '--line-2', '--ink', '--surface'].map(color) as [string, string, string, string, string];
    const fill = Object.fromEntries(ORDER.map((x) => [x, color(`--cat-${x}`)])) as Record<Category, string>;
    const text = Object.fromEntries(ORDER.map((x) => [x, readable(fill[x])])) as Record<Category, string>;
    const font = css.getPropertyValue('--font');
    c.textBaseline = 'middle';

    // How much a folder keeps above its content decides whether its name fits there.
    const head = new Map<string, number>();
    for (const x of all) {
      const parent = x.grouped ? x.path : parentOf(x.path);
      head.set(parent, Math.min(head.get(parent) ?? Infinity, x.y));
    }
    const write = (label: string, x: number, y: number, room: number, whole = false) => {
      if (room < 24) return;
      const fits = c.measureText(label).width;
      if (fits > room) {
        // Half a number would be read as another number.
        if (whole) return;
        const keep = Math.floor((label.length * (room - 8)) / fits);
        if (keep < 3) return;
        label = `${label.slice(0, keep)}…`;
      }
      c.fillText(label, x, y);
    };

    for (const x of all) {
      if (x.kind === 'dir') {
        c.globalAlpha = 1;
        c.fillStyle = x.depth % 2 ? raised : plane;
        c.fillRect(x.x, x.y, x.w, x.h);
        if (x.w > 5 && x.h > 5) {
          c.strokeStyle = line;
          c.lineWidth = 1;
          c.strokeRect(x.x + 0.5, x.y + 0.5, x.w - 1, x.h - 1);
        }
        const room = (head.get(x.path) ?? x.y + x.h) - x.y;
        if (room < 12) continue;
        c.fillStyle = ink;
        c.font = `600 11px ${font}`;
        write(shown(x.name), x.x + 6, x.y + Math.min(room, 18) / 2 + 0.5, x.w - 12);
        continue;
      }
      const dim = alone && (x.grouped || x.category !== alone);
      c.globalAlpha = dim ? 0.16 : 1;
      // A thin gap of the surface colour separates neighbours of the same kind.
      const gap = x.w > 6 && x.h > 6 ? 1 : x.w > 2 && x.h > 2 ? 0.5 : 0;
      c.fillStyle = x.grouped ? surface : fill[x.category];
      c.fillRect(x.x, x.y, x.w - gap, x.h - gap);
      if (x.grouped) {
        hatch(c, x.x, x.y, x.w - gap, x.h - gap, line);
        continue;
      }
      if (x.w < 44 || x.h < 18 || dim) continue;
      c.fillStyle = text[x.category];
      c.font = `11px ${font}`;
      write(shown(x.name), x.x + 5, x.y + 10, x.w - 10);
      if (x.h > 36) write(i18n.bytes(x.size), x.x + 5, x.y + 24, x.w - 10, true);
    }
    c.globalAlpha = 1;
  }
  function hatch(c: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, stroke: string) {
    if (w < 1 || h < 1) return;
    c.save();
    c.beginPath();
    c.rect(x, y, w, h);
    c.clip();
    c.strokeStyle = stroke;
    c.lineWidth = 0.75;
    c.beginPath();
    for (let i = -h; i < w; i += 5) {
      c.moveTo(x + i, y + h);
      c.lineTo(x + i + h, y);
    }
    c.stroke();
    c.restore();
  }
  function readable(hex: string): string {
    const [r, g, b] = [1, 3, 5].map((i) => {
      const v = parseInt(hex.slice(i, i + 2), 16) / 255;
      return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
    }) as [number, number, number];
    // Black or white, whichever has the higher contrast: at least 4.5 on any colour.
    return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.179 ? '#000000' : '#ffffff';
  }

  // --- Interaction ---
  function at(e: MouseEvent): Tile | undefined {
    const box = canvas!.getBoundingClientRect();
    const x = e.clientX - box.left;
    const y = e.clientY - box.top;
    return tiles.findLast((k) => x >= k.x && x < k.x + k.w && y >= k.y && y < k.y + k.h);
  }
  const itemOf = (x: Tile): Item => ({
    target: { location: explorer.location, path: x.path }, name: nameOf(x.path), kind: x.kind, size: x.size, addressable: !x.name.includes('\ufffd'),
  });
  const chosen = $derived.by(() => {
    const [item] = explorer.items;
    if (!item || explorer.items.length > 1) return undefined;
    return tiles.find((x) => !x.grouped && x.path === item.target.path);
  });
  function select(x: Tile | undefined) {
    if (x && !x.grouped) explorer.pick(itemOf(x));
    else explorer.clear();
  }
  function enter(x: Tile | undefined) {
    if (!x) return;
    if (x.grouped || x.kind === 'dir') app.go({ screen: 'explorer', location: explorer.location, path: x.path });
    else if (parentOf(x.path) === explorer.path) void openItem(itemOf(x));
    else explorer.show(explorer.location, x.path);
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === 'Enter' && chosen) enter(chosen);
    else if (e.key.startsWith('Arrow')) {
      const next = chosen ? neighbour(chosen, e.key) : tiles.find((x) => !x.grouped);
      if (next) select(next);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }
  /** The nearest tile in a direction; down enters a folder, up leaves it. */
  function neighbour(from: Tile, key: string): Tile | undefined {
    const horizontal = key === 'ArrowLeft' || key === 'ArrowRight';
    const sign = key === 'ArrowRight' || key === 'ArrowDown' ? 1 : -1;
    const [cx, cy] = [from.x + Math.min(from.w / 2, 20), from.y + Math.min(from.h / 2, 9)];
    let best: Tile | undefined;
    let least = Infinity;
    for (const x of tiles) {
      if (x === from || x.grouped || x.w < 3 || x.h < 3) continue;
      const dx = x.x + Math.min(x.w / 2, 20) - cx;
      const dy = x.y + Math.min(x.h / 2, 9) - cy;
      const [along, across] = horizontal ? [dx * sign, Math.abs(dy)] : [dy * sign, Math.abs(dx)];
      if (along <= 0.5) continue;
      const distance = along + across * 3;
      if (distance < least) {
        least = distance;
        best = x;
      }
    }
    return best;
  }

  const tip = $derived.by(() => {
    if (!hover) return null;
    const { tile } = hover;
    return {
      name: tile.grouped ? t.grouped : shown(tile.name),
      detail: `${i18n.bytes(tile.size)}, ${t.shareOfFolder(i18n.percent(tile.size / whole))}`,
      kind: tile.grouped ? '' : tile.kind === 'dir' ? t.folder : t.categories[tile.category],
      path: shown(tile.path),
    };
  });
</script>

<div class="map">
  <div class="area" bind:clientWidth={width} bind:clientHeight={height}>
    {#if error}
      <ScanGap {error} />
    {:else if loaded && !tiles.length}
      <p class="muted empty">{t.scanEmpty}</p>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_no_noninteractive_tabindex, a11y_click_events_have_key_events -->
      <canvas
        bind:this={canvas} style:width="{width}px" style:height="{height}px" tabindex="0" aria-label={t.mapLabel}
        onpointermove={(e) => {
          const tile = at(e);
          hover = tile ? { tile, x: e.offsetX, y: e.offsetY } : null;
        }}
        onpointerleave={() => (hover = null)}
        onclick={(e) => select(at(e))}
        ondblclick={(e) => enter(at(e))}
        oncontextmenu={(e) => {
          e.preventDefault();
          const tile = at(e);
          if (tile?.path !== chosen?.path) select(tile);
          openMenu(e.clientX, e.clientY);
        }}
        {onkeydown}
      ></canvas>
      <div class="marks">
      {#if hover}
        {const h = $derived(hover.tile)}
        <div class="over" style:transform="translate({h.x}px, {h.y}px)" style:width="{h.w}px" style:height="{h.h}px"></div>
      {/if}
      {#if chosen}
        <div class="chosen" style:transform="translate({chosen.x}px, {chosen.y}px)" style:width="{chosen.w}px" style:height="{chosen.h}px"></div>
      {/if}
      </div>
      {#if hover && tip}
        <div
          class="tip"
          style:left={hover.x < width / 2 ? `${hover.x + 14}px` : 'auto'} style:right={hover.x < width / 2 ? 'auto' : `${width - hover.x + 14}px`}
          style:top={hover.y < height / 2 ? `${hover.y + 14}px` : 'auto'} style:bottom={hover.y < height / 2 ? 'auto' : `${height - hover.y + 14}px`}
        >
          <strong class="name">{tip.name}</strong>
          <span>{tip.detail}</span>
          {#if tip.kind}<span class="muted">{tip.kind}</span>{/if}
          <span class="muted name">{tip.path}</span>
        </div>
      {/if}
      <span class="sr" aria-live="polite">{chosen ? `${shown(chosen.name)}, ${i18n.bytes(chosen.size)}` : ''}</span>
    {/if}
  </div>
  {#if present.size}
    <ul class="legend" aria-label={t.legend}>
      {#each ORDER.filter((c) => present.has(c)) as c (c)}
        <li>
          <button aria-pressed={only === c} onclick={() => (only = only === c ? null : c)}>
            <span class="key" style:background="var(--cat-{c})"></span>{t.categories[c]}{#if only === c}<Icon name="close" size={10} />{/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .map { height: 100%; display: flex; flex-direction: column; }
  .area { position: relative; flex: 1; min-height: 0; margin: 6px 6px 0; }
  canvas { position: absolute; inset: 0; display: block; }
  canvas:focus-visible { outline-offset: 2px; }
  /* While the window is resized, the marks still follow the old tiles. */
  .marks { position: absolute; inset: 0; overflow: hidden; pointer-events: none; }
  .over, .chosen { position: absolute; left: 0; top: 0; pointer-events: none; }
  .over { border: 1px solid var(--ink); }
  .chosen { border: 3px solid var(--ink); box-shadow: inset 0 0 0 1px var(--raised); }
  .tip { position: absolute; z-index: 3; display: grid; gap: 1px; max-width: 320px; padding: 7px 10px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); box-shadow: var(--shadow); pointer-events: none; font-size: 12px; overflow-wrap: anywhere; }
  .tip strong { font-size: 13px; }
  .legend { display: flex; flex-wrap: wrap; padding: 4px 4px; flex: none; }
  .legend button { display: flex; align-items: center; gap: 6px; height: 24px; padding: 0 7px; border: 1px solid transparent; border-radius: var(--radius); background: none; font-size: 12px; white-space: nowrap; }
  .legend button:hover { background: var(--hover); }
  .legend [aria-pressed='true'] { border-color: var(--accent); background: var(--wash); }
  .key { width: 10px; height: 10px; }
  .empty { padding: 24px 18px; }
</style>
