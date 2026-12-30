<script module lang="ts">
  const saved = () => {
    try {
      return localStorage.getItem('arpent-colours');
    } catch {
      return null;
    }
  };
  const colours = $state({ byType: saved() === 'types' });
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import type { Category, Contents } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { parentOf } from '../lib/paths';
  import { goAbove } from '../lib/state/actions.svelte';
  import type { Answer } from '../lib/state/follow.svelte';
  import Icon from './Icon.svelte';
  import ScanGap from './ScanGap.svelte';
  import Shelves from './Shelves.svelte';

  let { answer, only = $bindable(), openMenu }: { answer: Answer<Contents>; only: Category | null; openMenu: (x: number, y: number) => void } = $props();
  const t = $derived(i18n.t);
  const ORDER: Category[] = ['video', 'image', 'audio', 'document', 'archive', 'diskImage', 'code', 'program', 'other'];

  const byType = $derived(colours.byType || only !== null);
  function colour(types: boolean) {
    colours.byType = types;
    if (!types) only = null;
    try {
      localStorage.setItem('arpent-colours', types ? 'types' : 'shades');
    } catch { /* kept until the window closes */ }
  }

  const keyOf = (a: Answer<Contents>) => `${a.target.location}\0${a.target.path}`;
  interface Layer { key: string; answer: Answer<Contents>; cameFrom: string | null; focus: boolean }
  let layer = $state.raw<Layer | null>(null);
  let area: HTMLElement;

  // --- From one folder to the next ---
  // A shelf that is clicked opens until it fills the cabinet. Folders that follow each other
  // quickly, with the arrow keys, replace each other at once.
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  interface Opening { path: string; top: number; height: number }
  let opening: Opening | null = null;
  let changed = 0;
  let duration = 0;
  let grows: Opening | null = null;
  $effect.pre(() => {
    const next = answer;
    untrack(() => {
      const key = keyOf(next);
      if (layer?.key === key) return void (layer = { ...layer, answer: next });
      const before = layer?.answer.target;
      grows = before && opening && opening.path === before.path && parentOf(next.target.path) === before.path ? opening : null;
      opening = null;
      const now = performance.now();
      duration = !before || calm.matches || now - changed < 260 ? 0 : grows ? 210 : 130;
      changed = now;
      layer = {
        key, answer: next, cameFrom: before && before.location === next.target.location ? before.path : null,
        focus: !!area?.contains(document.activeElement),
      };
    });
  });
  function enter(node: HTMLElement) {
    const shelf = grows;
    const height = node.clientHeight;
    const ease = (x: number) => 1 - (1 - x) ** 4;
    if (!shelf) return { duration, css: (x: number) => `opacity: ${x}` };
    const above = Math.max(0, shelf.top);
    const below = Math.max(0, height - shelf.top - shelf.height);
    return { duration, easing: ease, css: (_: number, left: number) => `clip-path: inset(${above * left}px ${20 * left}px ${below * left}px)` };
  }
  /** Without shelves, the layer itself keeps the keyboard, to be able to go back up. */
  const hold = (l: Layer) => (node: HTMLElement) => {
    if (l.focus) node.focus({ preventScroll: true });
  };
  function up(e: KeyboardEvent, l: Layer) {
    if (e.target !== e.currentTarget || (e.key !== 'ArrowLeft' && e.key !== 'Backspace')) return;
    goAbove(l.answer.target);
    e.preventDefault();
    e.stopPropagation();
  }
  /** The former content stays behind the new one while it appears. */
  const leave = (_: HTMLElement) => ({ duration, css: () => '' });

  const present = $derived(
    new Set((layer?.answer.value?.shelves ?? []).flatMap((s) => [s, ...s.parts]).filter((x) => !x.grouped && x.size > 0).map((x) => x.category)),
  );
</script>

<div class="cabinet">
  <div class="area" bind:this={area}>
    {#each layer ? [layer] : [] as l (l.key)}
      <div class="layer" in:enter out:leave>
        {#if l.answer.error || !l.answer.value?.shelves.length}
          <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
          <div class="bare" role="group" tabindex="0" {@attach hold(l)} onkeydown={(e) => up(e, l)}>
            {#if l.answer.error}<ScanGap error={l.answer.error} />{:else}<p class="muted empty">{t.scanEmpty}</p>{/if}
          </div>
        {:else}
          <Shelves
            target={l.answer.target} contents={l.answer.value} {byType} {only} cameFrom={l.cameFrom} focus={l.focus} {openMenu}
            onopening={(top, height) => (opening = { path: l.answer.target.path, top, height })}
          />
        {/if}
      </div>
    {/each}
  </div>
  {#if present.size}
    <div class="foot">
    <div class="colours" role="group" aria-label={t.colours}>
      <button aria-pressed={!byType} onclick={() => colour(false)}>{t.byShade}</button>
      <button aria-pressed={byType} onclick={() => colour(true)}>{t.byTypeColour}</button>
    </div>
    {#if byType}<ul class="legend" aria-label={t.legend}>
      {#each ORDER.filter((c) => present.has(c) || c === only) as c (c)}
        <li>
          <button aria-pressed={only === c} onclick={() => (only = only === c ? null : c)}>
            <span class="key" style:background="var(--cat-{c})"></span>{t.categories[c]}{#if only === c}<Icon name="close" size={10} />{/if}
          </button>
        </li>
      {/each}
    </ul>{/if}
    </div>
  {/if}
</div>

<style>
  .cabinet { height: 100%; display: flex; flex-direction: column; }
  .area { position: relative; flex: 1; min-height: 0; overflow: hidden; }
  .layer { position: absolute; inset: 0; z-index: 1; background: var(--surface); }
  .layer:global([inert]) { z-index: 0; }
  .foot { display: flex; align-items: start; gap: 6px; flex: none; min-height: 32px; padding: 2px 12px 6px; }
  .colours { display: flex; flex: none; border: 1px solid var(--line); border-radius: var(--radius); }
  .colours button { height: 22px; padding: 0 8px; border: 0; background: none; font-size: 12px; color: var(--ink-2); }
  .colours button:hover { background: var(--hover); color: var(--ink); }
  .colours [aria-pressed='true'] { background: var(--wash); color: var(--ink); }
  .legend { display: flex; flex-wrap: wrap; flex: 1; }
  .legend button { display: flex; align-items: center; gap: 6px; height: 24px; padding: 0 7px; border: 1px solid transparent; border-radius: var(--radius); background: none; font-size: 12px; white-space: nowrap; color: var(--ink-2); }
  .legend button:hover { background: var(--hover); color: var(--ink); }
  .legend [aria-pressed='true'] { border-color: var(--accent); background: var(--wash); color: var(--ink); }
  .bare { height: 100%; }
  .bare:focus-visible { outline-offset: -2px; }
  .empty { padding: 24px 18px; }
</style>
