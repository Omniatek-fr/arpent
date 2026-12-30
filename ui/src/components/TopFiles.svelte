<script lang="ts">
  import { api } from '../lib/backend';
  import type { FileHit } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { nameOf, parentOf, shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import { Follow } from '../lib/state/follow.svelte';
  import ScanGap from './ScanGap.svelte';

  let { openMenu }: { openMenu: (x: number, y: number) => void } = $props();
  const t = $derived(i18n.t);
  const COUNT = 200;
  const follow = new Follow((target) => api.topFiles(target, COUNT));
  const answer = $derived(follow.answer?.target.location === explorer.location ? follow.answer : null);
  const files = $derived(answer?.value ?? null);
  const error = $derived(answer?.error);
  /** The folder that this list is about. */
  const base = $derived(answer?.target ?? { location: explorer.location, path: explorer.viewed });
  let list = $state<HTMLElement>();

  $effect(() => {
    void explorer.version;
    void app.scans[explorer.location];
    follow.ask({ location: explorer.location, path: explorer.viewed });
  });

  const at = $derived(files?.findIndex((f) => explorer.chosen.length === 1 && f.path === explorer.chosen[0]!.target.path) ?? -1);
  const pick = (f: FileHit) =>
    explorer.pick({
      target: { location: base.location, path: f.path }, name: nameOf(f.path), kind: 'file', size: f.size, addressable: !f.path.includes('\ufffd'),
    }, base.path);
  function onkeydown(e: KeyboardEvent) {
    if (!files?.length || e.altKey || e.ctrlKey) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) {
      const next = files[Math.min(files.length - 1, Math.max(0, at + step))]!;
      pick(next);
      list?.children[files.indexOf(next)]?.scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'Enter' && files[at]) explorer.show(base.location, files[at]!.path);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
  const folder = (f: FileHit) => shown(parentOf(f.path).slice(base.path ? base.path.length + 1 : 0));
</script>

{#if error}<ScanGap {error} />
{:else if files && !files.length}<p class="muted empty">{t.scanEmpty}</p>
{:else if files}
  <div class="files" role="listbox" tabindex="0" aria-label={t.topFiles} aria-activedescendant={at >= 0 ? `top-${at}` : undefined} bind:this={list} {onkeydown}>
    {#each files as f, i (f.path.includes('\ufffd') ? `\0${i}` : f.path)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        id="top-{i}" class="hit" role="option" tabindex="-1" aria-selected={i === at} title={shown(f.path)}
        onpointerdown={(e) => {
          if (e.button === 2 && i === at) return;
          pick(f);
          drag.arm(e, () => explorer.items);
        }}
        ondblclick={() => explorer.show(base.location, f.path)}
        oncontextmenu={(e) => {
          e.preventDefault();
          openMenu(e.clientX, e.clientY);
        }}
      >
        <span class="key" style:background="var(--cat-{f.category})"></span>
        <span class="who"><span class="cut name">{shown(nameOf(f.path))}</span><span class="cut muted name">{folder(f)}</span></span>
        <span class="date">{f.modified === null ? '' : i18n.date(f.modified)}</span>
        <span class="size">{i18n.bytes(f.size)}</span>
      </div>
    {/each}
  </div>
{/if}

<style>
  .files { height: 100%; overflow: auto; container-type: inline-size; }
  .hit { display: grid; grid-template-columns: 10px minmax(0, 1fr) auto 76px; align-items: center; gap: 10px; height: 40px; padding: 0 12px; border-bottom: 1px solid var(--line); }
  .hit:hover { background: var(--hover); }
  .hit[aria-selected='true'] { background: var(--wash); }
  .files:focus-visible { outline-offset: -2px; }
  .who { display: grid; min-width: 0; line-height: 1.3; }
  .who .muted { font-size: 12px; min-height: 15px; }
  .date { color: var(--ink-2); font-size: 12px; }
  .size { text-align: right; font-weight: 600; }
  .empty { padding: 24px 18px; }
  @container (max-width: 420px) { .date { display: none; } .hit { grid-template-columns: 10px minmax(0, 1fr) 76px; } }
</style>
