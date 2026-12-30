<script lang="ts">
  import logo from '../assets/omniatek.jpg';
  import type { Location, Server } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { isFull, usedRatio } from '../lib/space';
  import { openLocation } from '../lib/state/actions.svelte';
  import { app } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { locationMenu } from '../lib/state/duplicates.svelte';
  import { withMenu } from '../lib/state/menu.svelte';
  import Gauge from './Gauge.svelte';
  import Icon from './Icon.svelte';

  const t = $derived(i18n.t);
  let open = $state(innerWidth >= 760);
  let folded = $state<Record<string, boolean>>({});
  const current = $derived(app.view.screen === 'explorer' ? app.view.location : null);

  const stateText = (s: Server) =>
    s.state === 'offline' ? t.off : s.state === 'connecting' ? t.connecting : s.access === 'required' ? t.locked : '';
</script>

<svelte:window
  onkeydown={(e) => {
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'b' && !app.dialog) {
      e.preventDefault();
      open = !open;
    }
  }}
/>

{#snippet place(l: Location, off: boolean)}
  <li>
    <button
      class={['item leaf', { drop: drag.over(l.id), off }]} data-drop={l.id}
      aria-current={current === l.id ? 'page' : undefined} title="{shown(l.label)}, {l.address}" onclick={() => openLocation(l.id)}
      {@attach withMenu(() => locationMenu(l))}
    >
      <Icon name={l.kind === 'removable' ? 'usb' : l.kind === 'fixed' ? 'disk' : 'share'} />
      {#if open}
        <span class="cut name">{shown(l.label)}</span>
        {#if l.space}
          <span class={['figure', { full: isFull(l.space) && !off }]}>
            {#if isFull(l.space) && !off}<Icon name="warning" size={12} />{/if}{i18n.percent(usedRatio(l.space))}
          </span>
          <span class="scale"><Gauge space={l.space} {off} thin /></span>
        {/if}
      {/if}
    </button>
  </li>
{/snippet}

<nav class={{ open }} aria-label={t.navigation}>
  <div class="top">
    {#if open}<span class="brand">Arpent</span>{/if}
    <button class="tool" aria-expanded={open} aria-label={open ? t.sidebarHide : t.sidebarShow} title="{open ? t.sidebarHide : t.sidebarShow} (Ctrl+B)" onclick={() => (open = !open)}>
      <Icon name="sidebar" />
    </button>
  </div>
  <button class="maker" aria-label="{t.help.byBefore} Omniatek" title={t.help.aboutMaker} onclick={() => app.open({ kind: 'help', section: 'about' })}>
    <img src={logo} alt="" width="28" height="28" />{#if open}<span>{t.help.byBefore} <b>Omniatek</b></span>{/if}
  </button>
  <div class="tree">
    <button class="item" aria-current={app.view.screen === 'storage' ? 'page' : undefined} title={t.storage} onclick={() => app.go({ screen: 'storage' })}>
      <Icon name="storage" />{#if open}<span>{t.storage}</span>{/if}
    </button>
    <button class="item" aria-current={app.view.screen === 'duplicates' ? 'page' : undefined} title={t.dup.title} onclick={() => app.go({ screen: 'duplicates' })}>
      <Icon name="duplicates" />{#if open}<span>{t.dup.title}</span>{/if}
    </button>

    {#if open}<h2>{t.thisComputer}</h2>{:else}<hr />{/if}
    <ul>{#each app.locals as l (l.id)}{@render place(l, false)}{/each}</ul>

    {#if open}<h2>{t.servers}</h2>{:else}<hr />{/if}
    <ul>
      {#each app.servers as s (s.id)}
        {const locked = $derived(s.access === 'required' && s.state !== 'connected')}
        <li>
          <button
            class={['item server', { off: s.state === 'offline' }]} title="{shown(s.name)}, {shown(s.address)}{stateText(s) ? `, ${stateText(s)}` : ''}"
            aria-expanded={s.shares.length ? !folded[s.id] : undefined}
            onclick={() => {
              if (s.shares.length) folded[s.id] = !folded[s.id];
              else if (s.state !== 'offline') void app.connect(s);
            }}
          >
            <Icon name="server" />
            {#if open}
              <span class="cut name">{shown(s.name)}</span>
              <span class="figure">
                {#if s.state === 'offline'}<Icon name="off" size={12} />{t.off}
                {:else if s.state === 'connecting'}{t.connecting}
                {:else if locked}<Icon name="lock" size={12} /><span class="sr">{t.locked}</span>{/if}
                {#if s.shares.length}<span class={['twist', { folded: folded[s.id] }]}><Icon name="down" size={12} /></span>{/if}
              </span>
            {/if}
          </button>
          {#if s.shares.length && !folded[s.id]}
            <ul class="shares">{#each s.shares as l (l.id)}{@render place(l, s.state === 'offline')}{/each}</ul>
          {/if}
        </li>
      {/each}
    </ul>
  </div>
  <div class="foot">
    <button class="item" title={t.addServer} onclick={() => app.open({ kind: 'addServer' })}><Icon name="plus" />{#if open}<span>{t.addServer}</span>{/if}</button>
    <button class="item" title="{t.settings} (Ctrl+,)" onclick={() => app.open({ kind: 'settings' })}><Icon name="settings" />{#if open}<span>{t.settings}</span>{/if}</button>
    <button class="item" title="{t.help.title} (F1)" aria-keyshortcuts="F1" onclick={() => app.open({ kind: 'help' })}><Icon name="help" />{#if open}<span>{t.help.title}</span><span class="figure">F1</span>{/if}</button>
  </div>
</nav>

<style>
  nav { width: 44px; flex: none; display: flex; flex-direction: column; min-height: 0; background: var(--plane); }
  nav.open { width: 224px; }
  .top { display: flex; align-items: center; justify-content: space-between; height: 44px; padding: 0 8px; flex: none; }
  .brand { padding-left: 8px; font-size: 15px; font-weight: 600; }
  .top .tool[aria-expanded='true']:not(:hover) { background: none; }
  .maker { display: flex; align-items: center; gap: 8px; flex: none; height: 36px; margin: -6px 4px 8px; padding: 0 4px; border: 0; border-radius: var(--radius); background: none; text-align: left; }
  .open .maker { padding-left: 12px; }
  .maker:hover { background: var(--hover); }
  .maker:hover span { text-decoration: underline; text-underline-offset: 3px; }
  .maker:focus-visible { outline-offset: -2px; }
  .maker img { display: block; }
  .maker b { font-weight: 600; }
  .tree { flex: 1; min-height: 0; overflow: auto; padding: 0 4px 8px; }
  h2 { margin: 16px 0 4px; padding: 0 12px; font-size: 12px; color: var(--ink-2); }
  hr { margin: 8px 6px; border: 0; border-top: 1px solid var(--line); }
  .item {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 28px;
    padding: 0 10px;
    border: 1px solid transparent;
    border-radius: var(--radius);
    background: none;
    text-align: left;
  }
  .item :global(svg) { color: var(--ink-2); }
  .item:hover { background: var(--hover); }
  .item[aria-current] { background: var(--wash); font-weight: 600; }
  .item.drop { border-color: var(--accent); background: var(--wash); }
  .item:focus-visible { outline-offset: -2px; }
  .open .leaf { height: 34px; padding-bottom: 5px; }
  .open .shares .leaf { padding-left: 26px; }
  .off { color: var(--ink-2); }
  .figure { margin-left: auto; display: flex; align-items: center; gap: 4px; flex: none; font-size: 12px; font-weight: 400; color: var(--ink-2); }
  .figure.full { color: var(--full-ink); font-weight: 600; }
  .figure.full :global(svg) { color: inherit; }
  .scale { position: absolute; left: 34px; right: 10px; bottom: 4px; }
  .scale :global(.gauge) { height: 2px; }
  .shares .scale { left: 50px; }
  .twist { transition: rotate 140ms ease-out; }
  .twist.folded { rotate: -90deg; }
  .foot { flex: none; padding: 4px; border-top: 1px solid var(--line); }
</style>
