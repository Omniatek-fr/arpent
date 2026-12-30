<script module lang="ts">
  // The first click replaces the shelves, and the second one lands on the next cabinet: a
  // double click is for what was under the first.
  let pressed: Item | undefined;
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  // One folder seen as a cabinet: a shelf for each item, as thick as the item is big.
  import type { Category, Contents, Part, Shelf, Target } from '../lib/api';
  import { BOARD, childHolding, thicknesses } from '../lib/cabinet';
  import { i18n } from '../lib/i18n/index.svelte';
  import { nameOf, shown } from '../lib/paths';
  import { goAbove, openItem, placeName } from '../lib/state/actions.svelte';
  import type { Item } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import Icon from './Icon.svelte';

  let { target, contents, byType, only, cameFrom, focus, openMenu, onopening }: {
    target: Target; contents: Contents;
    /** Colours tell the type of the content, instead of the rank of the shelf. */
    byType: boolean;
    only: Category | null;
    /** Path of the folder shown before. */
    cameFrom: string | null;
    /** The keyboard was in the cabinet shown before. */
    focus: boolean;
    openMenu: (x: number, y: number) => void;
    /** A shelf is about to open: where it is, from the top of the view. */
    onopening: (top: number, height: number) => void;
  } = $props();
  const t = $derived(i18n.t);

  const TOP = 8;
  const FOOT = 18;
  const MARGIN = 120;
  const LABEL = 26;
  const CAPTION = 17;

  let width = $state(0);
  let height = $state(0);
  let top = $state(0);
  let scroller: HTMLElement;

  const { shelves } = $derived(contents);
  const SHADES = 8;
  /** Few shelves take neighbouring shades, many share the whole range. */
  function shade(rank: number): string {
    const steps = Math.min(Math.max(shelves.length - 1, SHADES - 1), 23);
    const at = (Math.min(rank, steps) / steps) * (SHADES - 1);
    const below = Math.min(Math.floor(at), SHADES - 2);
    return `color-mix(in oklab, var(--shade-${below + 1}) ${Math.round((at - below) * 100)}%, var(--shade-${below}))`;
  }
  const heights = $derived(thicknesses(shelves.map((s) => s.size), Math.max(120, height - TOP - FOOT - 8)));
  /** Where each shelf starts, and where the last one ends, on whole pixels. */
  const tops = $derived.by(() => {
    const out = [0];
    let y = 0;
    for (const h of heights) out.push(Math.round((y += h + BOARD)));
    return out;
  });
  const total = $derived(tops.at(-1)!);
  /** Last shelf that starts at or above `y`. */
  const shelfAt = (y: number) => {
    let [low, high] = [0, shelves.length - 1];
    while (low < high) {
      const middle = (low + high + 1) >> 1;
      if (tops[middle]! <= y) low = middle;
      else high = middle - 1;
    }
    return low;
  };
  const from = $derived(shelfAt(top - MARGIN));
  const to = $derived(Math.min(shelves.length, shelfAt(top + height + MARGIN) + 1));

  /** Selected items: `true` for the shelf itself, `false` for something on it. */
  const marks = $derived.by(() => {
    const out = new Map<string, boolean>();
    for (const { target: { location, path } } of explorer.chosen) {
      const child = location === target.location ? childHolding(target.path, path) : null;
      if (child !== null) out.set(child, out.get(child) || child === path);
    }
    return out;
  });

  // After an operation the same shelves take their new thickness; a resize is followed at once.
  let settling = $state(false);
  let first = true;
  $effect(() => {
    void contents;
    if (first) return void (first = false);
    settling = true;
    const timer = setTimeout(() => (settling = false), 220);
    return () => clearTimeout(timer);
  });

  // --- What stands on a shelf ---
  /** Items too narrow to be drawn join the grouped one. */
  function things(shelf: Shelf): Part[] {
    const room = width - 40;
    const wide = shelf.parts.filter((p) => !p.grouped && (p.size / shelf.size) * room >= 5);
    const rest = shelf.size - wide.reduce((a, p) => a + p.size, 0);
    if ((rest / shelf.size) * room < 3) return wide;
    return [...wide, { name: '', path: shelf.path, kind: 'file', size: rest, category: 'other', grouped: true }];
  }
  /** They stand on the board and leave air above; the thickness stays that of the shelf. */
  const standing = (room: number) => Math.min(room - 2, Math.max(28, room * 0.5), 96);

  // --- Actions ---
  const itemOf = (s: Part): Item => ({
    target: { location: target.location, path: s.path }, name: nameOf(s.path), kind: s.kind, size: s.size, addressable: !s.name.includes('\ufffd'),
  });
  function go(s: Shelf | undefined) {
    if (!s || s.grouped) return;
    if (s.kind !== 'dir' || !itemOf(s).addressable) return explorer.pick(itemOf(s), target.path);
    const i = shelves.indexOf(s);
    onopening(TOP + tops[i]! - scroller.scrollTop, heights[i]!);
    explorer.pick(itemOf(s));
  }
  function menuOn(s: Shelf | undefined, x: number, y: number) {
    if (!s || s.grouped) explorer.look(target.path);
    else if (!marks.get(s.path)) explorer.pick(itemOf(s), target.path);
    openMenu(x, y);
  }

  const shelfOf = (e: Event) => {
    const at = (e.target as HTMLElement).closest<HTMLElement>('[data-shelf]')?.dataset.shelf;
    return at === undefined ? undefined : shelves[Number(at)];
  };

  // --- Keyboard ---
  let at = $state(-1);
  $effect.pre(() => {
    if (at < 0 && cameFrom) at = shelves.findIndex((s) => !s.grouped && s.path === cameFrom);
  });
  function reveal(i: number) {
    const y = tops[i]!;
    const room = scroller.clientHeight;
    if (y < scroller.scrollTop) scroller.scrollTop = i ? y : 0;
    else if (tops[i + 1]! + TOP > scroller.scrollTop + room) scroller.scrollTop = Math.min(y, tops[i + 1]! + TOP - room);
  }
  /** What the keyboard outlines is what Delete, Cut, Copy and Rename act on. */
  function outline() {
    const shelf = shelves[at];
    if (shelf && !shelf.grouped) explorer.pick(itemOf(shelf), target.path);
    else explorer.look(target.path);
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.altKey || e.metaKey || (e.ctrlKey && e.key !== 'Enter')) return;
    const page = () => shelfAt(tops[Math.max(0, at)]! + scroller.clientHeight * 0.9);
    const back = () => shelfAt(Math.max(0, tops[Math.max(0, at)]! - scroller.clientHeight * 0.9));
    const next: Record<string, () => number> = {
      ArrowDown: () => at + 1, ArrowUp: () => at - 1, Home: () => 0, End: () => shelves.length - 1, PageDown: page, PageUp: back,
    };
    const shelf = shelves[at];
    if (e.key in next) {
      at = Math.min(shelves.length - 1, Math.max(0, next[e.key]!()));
      reveal(at);
      outline();
    } else if (e.key === 'Enter' && shelf && !shelf.grouped) {
      if (e.ctrlKey || shelf.kind !== 'dir') void openItem(itemOf(shelf));
      else go(shelf);
    } else if (e.key === 'ArrowRight') {
      if (shelf?.kind === 'dir' && !shelf.grouped) go(shelf);
    } else if (e.key === 'ArrowLeft' || e.key === 'Backspace') {
      goAbove(target);
    } else if (e.key === ' ') {
      if (shelf && !shelf.grouped) explorer.pick(itemOf(shelf), target.path);
    } else if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
      const box = scroller.getBoundingClientRect();
      menuOn(shelf, box.left + 48, box.top + TOP + (at < 0 ? 0 : tops[at]! - scroller.scrollTop) + 22);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }
  onMount(() => {
    if (at >= 0) reveal(at);
    if (!focus) return;
    scroller.focus({ preventScroll: true });
    if (at >= 0) outline();
  });

  // --- Details under the mouse ---
  let tip = $state.raw<{ shelf: Shelf; part: Part | null; x: number; y: number } | null>(null);
  let waiting: ReturnType<typeof setTimeout> | undefined;
  function point(e: PointerEvent) {
    clearTimeout(waiting);
    const shelf = drag.items ? undefined : shelfOf(e);
    if (!shelf) return void (tip = null);
    const part = (e.target as HTMLElement).closest<HTMLElement>('[data-part]')?.dataset.part;
    const box = scroller.getBoundingClientRect();
    const next = { shelf, part: part === undefined ? null : things(shelf)[Number(part)]!, x: e.clientX - box.left, y: e.clientY - box.top };
    if (tip) tip = next;
    else waiting = setTimeout(() => (tip = next), 350);
  }
  const leave = () => {
    clearTimeout(waiting);
    tip = null;
  };
  $effect(() => leave);

  const files = (s: Shelf) => t.fileCount(i18n.number(s.files), s.files === 1);
  const titleOf = (s: Shelf) => (s.grouped ? t.shelfOthers(i18n.number(s.files), s.files === 1) : shown(s.name));
  const kindOf = (p: Part) => t.categories[p.category];
  const share = (s: Part) => i18n.percent(contents.bytes ? s.size / contents.bytes : 0);
</script>

<div class="wrap">
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="scroller" role="listbox" tabindex="0" aria-label={t.cabinetLabel(placeName(target))} aria-describedby="cabinet-help" aria-multiselectable="true"
    aria-activedescendant={at >= from && at < to ? `shelf-${at}` : undefined}
    bind:this={scroller} bind:clientWidth={width} bind:clientHeight={height} onscroll={() => { top = scroller.scrollTop; leave(); }} {onkeydown}
    onclick={(e) => {
      if (e.detail > 1) return;
      const shelf = shelfOf(e);
      pressed = shelf && !shelf.grouped ? itemOf(shelf) : undefined;
      if (shelf) at = shelves.indexOf(shelf);
      go(shelf);
    }}
    ondblclick={() => openItem(pressed)}
    onpointerdown={(e) => {
      leave();
      const shelf = shelfOf(e);
      if (shelf && !shelf.grouped) drag.arm(e, () => (marks.get(shelf.path) ? explorer.items : [itemOf(shelf)]));
    }}
    onpointermove={point} onpointerleave={leave}
    oncontextmenu={(e) => {
      e.preventDefault();
      leave();
      menuOn(shelfOf(e), e.clientX, e.clientY);
    }}
  >
    <div class="case" role="presentation">
      <div class={['inside', { settling }]} role="presentation" style:height="{total - BOARD}px">
        {#each shelves.slice(from, to) as s, n (s.grouped ? '\0' : `${s.path}${s.name.includes('\ufffd') ? `\0${from + n}` : ''}`)}
          {const i = $derived(from + n)}
          {const h = $derived(tops[i + 1]! - tops[i]! - BOARD)}
          {const captioned = $derived(h >= (s.parts.length ? 92 : 52))}
          {const room = $derived(h - LABEL - (captioned ? CAPTION : 0))}
          {const dir = $derived(s.kind === 'dir' && !s.grouped)}
          <div
            id="shelf-{i}" class={['shelf', { dir, thick: h >= 40, others: s.grouped, dim: only && (s.grouped || s.category !== only), marked: marks.get(s.path) && !s.grouped, holds: marks.get(s.path) === false && !s.grouped, focused: i === at, drop: dir && drag.over(target.location, s.path) }]}
            role="option" tabindex="-1" aria-selected={!s.grouped && !!marks.get(s.path)} aria-setsize={shelves.length} aria-posinset={i + 1}
            aria-label="{titleOf(s)}, {i18n.bytes(s.size)}, {t.shareOfFolder(share(s))}{s.grouped ? '' : `, ${kindOf(s)}`}{dir ? `, ${files(s)}` : ''}"
            data-shelf={i} data-drop={dir ? target.location : undefined} data-path={dir ? s.path : undefined}
            style:transform="translateY({tops[i]}px)" style:height="{h}px" style:--tone={byType ? `var(--cat-${s.category})` : shade(i)}
          >
            <div class="label">
              {#if !s.grouped}<Icon name={dir ? 'folder' : s.kind === 'symlink' ? 'link' : 'file'} size={14} />{/if}
              <span class="cut name">{titleOf(s)}</span>
              <span class="share">{share(s)}</span>
              <span class="size">{i18n.bytes(s.size)}</span>
            </div>
            {#if captioned && !s.grouped}<p class="cut">{kindOf(s)}{dir ? `, ${files(s)}` : ''}</p>{/if}
            {#if s.parts.length && room >= 16}
              <div class="things" style:height="{standing(room)}px">
                {#each things(s) as p, k (k)}
                  <div class={['thing', { others: p.grouped, off: only && (p.grouped || p.category !== only) }]} data-part={k} style:flex-grow={p.size / s.size} style:--tone={byType ? `var(--cat-${p.category})` : undefined}>
                    {#if !p.grouped && standing(room) >= 22}<span class="fits"><i></i><span class="name">{shown(p.name)}</span></span>{/if}
                  </div>
                {/each}
              </div>
            {/if}
          </div>
          {#if i < shelves.length - 1}<div class="board" style:transform="translateY({tops[i + 1]! - BOARD}px)"></div>{/if}
        {/each}
      </div>
    </div>
    <div class="plinth" role="presentation"></div>
  </div>
  {#if tip}
    {const about = $derived(tip.part ?? tip.shelf)}
    <div
      class="tip"
      style:left={tip.x < width / 2 ? `${tip.x + 14}px` : 'auto'} style:right={tip.x < width / 2 ? 'auto' : `${width - tip.x + 14}px`}
      style:top={tip.y < height / 2 ? `${tip.y + 18}px` : 'auto'} style:bottom={tip.y < height / 2 ? 'auto' : `${height - tip.y + 12}px`}
    >
      <strong class="name">{tip.part ? (tip.part.grouped ? t.shelfMinor : shown(tip.part.name)) : titleOf(tip.shelf)}</strong>
      <span>{i18n.bytes(about.size)}, {tip.part ? t.shareOf(i18n.percent(about.size / tip.shelf.size), shown(tip.shelf.name)) : t.shareOfFolder(share(about))}</span>
      {#if !about.grouped}<span class="muted">{kindOf(about)}{!tip.part && tip.shelf.kind === 'dir' ? `, ${files(tip.shelf)}` : ''}</span>{/if}
    </div>
  {/if}
  <span class="sr" id="cabinet-help">{t.cabinetHelp}</span>
</div>

<style>
  .wrap { position: absolute; inset: 0; }
  .scroller { position: absolute; inset: 0; padding: 0 12px 8px; overflow: hidden auto; background: var(--surface); overscroll-behavior: contain; }
  .scroller:focus-visible { outline: none; }
  .case { padding: 8px; border: 1px solid var(--case-edge); border-radius: var(--radius); background: var(--case); box-shadow: var(--case-shadow); }
  .inside { position: relative; background: var(--case-back); }
  .plinth { height: 6px; margin: 0 9px; background: linear-gradient(var(--plinth-top), var(--plinth)); border-radius: 0 0 1px 1px; }

  .shelf {
    --fill: color-mix(in oklab, var(--tone) var(--lacquer), var(--case-back));
    position: absolute; inset: 0 0 auto; display: flex; flex-direction: column; overflow: hidden;
    /* The board above casts its shadow on the back of the shelf. */
    background: linear-gradient(var(--under), transparent 5px), var(--fill);
    color: var(--on-cat);
  }
  .shelf.others { --fill: var(--case-back); color: var(--ink); }
  .shelf.dim { --fill: color-mix(in oklab, var(--tone) 12%, var(--case-back)); color: var(--ink-2); }
  .shelf:not(.others):hover { --fill: color-mix(in oklab, var(--tone) var(--lacquer-lit), var(--case-back)); }
  .shelf.dim:hover { --fill: color-mix(in oklab, var(--tone) 24%, var(--case-back)); color: var(--ink); }
  .board { position: absolute; inset: 0 -1px auto; height: 3px; background: var(--case); box-shadow: 0 -1px 0 var(--ledge); }
  .settling .shelf, .settling .board { transition: transform 200ms cubic-bezier(0.22, 1, 0.36, 1), height 200ms cubic-bezier(0.22, 1, 0.36, 1); }

  .label { display: flex; align-items: center; gap: 8px; flex: 1 0 22px; max-height: 40px; padding: 0 10px; }
  .shelf:has(.things) .label, .shelf:has(p) .label { flex: none; height: 26px; padding-top: 2px; }
  .label .name { flex: 1; }
  .thick .label .name, .thick .size { font-weight: 600; }
  .share, .size { flex: none; text-align: right; white-space: nowrap; }
  .share { width: 52px; }
  .size { width: 66px; }
  p { flex: none; height: 17px; padding: 0 10px 0 32px; font-size: 12px; line-height: 15px; }

  .things { display: flex; align-items: stretch; gap: 2px; margin: auto 10px 0; }
  .thing {
    flex: 0 1 0; min-width: 2px; overflow: hidden; border-radius: 2px 2px 0 0;
    background: linear-gradient(var(--shine), transparent 1px), color-mix(in oklab, var(--tone) var(--tint), var(--thing-base));
    color: var(--on-cat); font-size: 12px;
  }
  .thing.others { background: color-mix(in oklab, var(--lift) var(--rest), transparent); }
  .thing.off { background: color-mix(in oklab, var(--ink) 6%, transparent); color: var(--ink-2); }
  /* A name that does not fit goes to a second line, out of sight: never a piece of a name. */
  .fits { display: flex; flex-wrap: wrap; height: 18px; margin: 3px 6px 0; overflow: hidden; line-height: 18px; }
  .fits i { width: 0; height: 18px; }
  .fits .name { white-space: nowrap; }

  .marked::after, .holds::after, .drop::after { content: ''; position: absolute; inset: 0; border: 2px solid var(--ink); box-shadow: inset 0 0 0 1px var(--raised); pointer-events: none; }
  .holds::after { border: 1px dashed var(--ink); box-shadow: none; }
  .drop::after { border-color: var(--accent); }
  .scroller:focus-visible .focused { outline: 2px solid var(--accent); outline-offset: -1px; z-index: 1; overflow: visible; box-shadow: 0 0 0 3px var(--raised); }

  .tip { position: absolute; z-index: 3; display: grid; gap: 1px; max-width: 300px; padding: 7px 10px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); box-shadow: var(--shadow); pointer-events: none; font-size: 12px; overflow-wrap: anywhere; }
  .tip strong { font-size: 13px; }
</style>
