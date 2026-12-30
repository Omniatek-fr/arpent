<script lang="ts">
  import logo from '../assets/omniatek.jpg';
  import type { Location, Server } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { disks, isFull, usedRatio } from '../lib/space';
  import { openLocation } from '../lib/state/actions.svelte';
  import { app } from '../lib/state/app.svelte';
  import { drag } from '../lib/state/drag.svelte';
  import { locationMenu } from '../lib/state/duplicates.svelte';
  import { menu, withMenu, type MenuEntry } from '../lib/state/menu.svelte';
  import ErrorText from './ErrorText.svelte';
  import Gauge from './Gauge.svelte';
  import Icon from './Icon.svelte';
  import Strip from './Strip.svelte';

  const t = $derived(i18n.t);
  const reachable = $derived([...app.locals, ...app.servers.filter((s) => s.state === 'connected').flatMap((s) => s.shares)]);
  const counted = $derived(disks(reachable));
  const total = $derived(counted.reduce((a, d) => a + d.space.total, 0));
  const free = $derived(counted.reduce((a, d) => a + d.space.free, 0));
  const missing = $derived(
    app.locations.length - reachable.filter((l) => l.space).length + app.servers.filter((s) => s.state !== 'connected' && !s.shares.length).length,
  );

  const twin = (l: Location, among: Location[]) =>
    l.spaceGroup ? among.slice(0, among.indexOf(l)).find((o) => o.spaceGroup === l.spaceGroup) : undefined;

  function status(s: Server): string {
    if (s.state === 'offline') return t.off;
    if (s.state === 'connecting') return t.connecting;
    if (s.state === 'connected') return s.username && s.access !== 'guest' ? t.asUser(shown(s.username)) : t.asGuest;
    return s.access === 'required' ? t.locked : t.notConnected;
  }
  function serverMenu(e: MouseEvent, s: Server) {
    const entries: MenuEntry[] = [];
    if (s.state !== 'connecting') entries.push({ label: t.signInOther, icon: 'lock', run: () => app.open({ kind: 'login', server: s }) });
    entries.push({ label: t.forget, icon: 'close', run: () => app.open({ kind: 'forget', server: s }) });
    menu.under(e.currentTarget as HTMLElement, entries);
  }
</script>

{#snippet place(l: Location, off: boolean, among: Location[])}
  {const scan = $derived(app.scans[l.id])}
  {const same = $derived(twin(l, among))}
  {const scanning = $derived(app.scanJob(l.id))}
  <li class={['place', { off, drop: drag.over(l.id) }]} data-drop={l.id} {@attach withMenu(() => locationMenu(l))}>
    <Icon name={l.kind === 'removable' ? 'usb' : l.kind === 'fixed' ? 'disk' : 'share'} />
    <div class="who">
      <button class="open cut name" onclick={() => openLocation(l.id)}>{shown(l.label)}</button>
      <div class="cut address" title={shown(l.address)}>
        {shown(l.address)}{#if l.readOnly}, {t.readOnly.toLowerCase()}{/if}
      </div>
    </div>
    {#if l.space}
      <div class="bar"><Gauge space={l.space} {off} /></div>
      <div class="figures">
        <span><b>{i18n.percent(usedRatio(l.space))}</b> {t.freeOf(i18n.bytes(l.space.free), i18n.bytes(l.space.total))}</span>
        <span class="note">
          {#if off}{t.offHint}
          {:else}
            {#if isFull(l.space)}<span class="full"><Icon name="warning" size={12} />{t.nearlyFull}</span>{/if}
          {/if}
        </span>
      </div>
    {:else}
      {const server = $derived(app.serverOf(l.id))}
      <div class="unknown">
        {#if server?.state === 'connected' && server.access === 'guest'}
          {t.signInNeeded}
          <button class="btn small" aria-label="{t.signIn}: {shown(l.label)}" onclick={() => app.open({ kind: 'login', server })}>{t.signIn}</button>
        {:else}{t.spaceUnknown}{/if}
      </div>
    {/if}
    <div class="scan">
      {#if scanning}{t.scanning}{:else if scan}{t.scannedAgo(i18n.age(scan.finishedAt))}{:else}{t.neverScanned}{/if}
      {#if same}<div class="cut" title={t.sameDisk(shown(same.label))}>{t.sameDisk(shown(same.label))}</div>{/if}
    </div>
    <button class="btn small" disabled={off || !!scanning} onclick={() => app.startScan(l.id)} aria-label="{scan ? t.rescan : t.scan}: {shown(l.label)}">
      <Icon name="scan" size={14} />{t.scan}
    </button>
  </li>
{/snippet}

<div class="page">
  <header>
    <h1>{t.storage}</h1>
    <div class="buttons">
      <button class="btn" disabled={app.discovering} onclick={() => { void app.discover(); void app.refreshSpaces(); }}>
        <span class={['spin', { on: app.discovering }]}><Icon name="refresh" size={14} /></span>{t.searchServers}
      </button>
      <button class="btn" onclick={() => app.open({ kind: 'addServer' })}><Icon name="plus" size={14} />{t.addServer}</button>
    </div>
  </header>

  {#if counted.length}
    <section class="sum" aria-label={t.total}>
      <dl>
        <div><dt>{t.total}</dt><dd>{i18n.bytes(total)}</dd></div>
        <div><dt><span class="key used"></span>{t.used}</dt><dd>{i18n.bytes(total - free)}</dd></div>
        <div><dt><span class="key"></span>{t.free}</dt><dd>{i18n.bytes(free)}</dd></div>
      </dl>
      <Strip items={counted} />
      <p class="muted">{t.stripHint} {t.counted(counted.length)}{missing ? `, ${t.notCounted(missing)}` : ''}.</p>
    </section>
  {/if}

  <section>
    <h2>{t.thisComputer}</h2>
    <ul>{#each app.locals as l (l.id)}{@render place(l, false, app.locals)}{/each}</ul>
  </section>

  {#each app.servers as s (s.id)}
    {const locked = $derived(s.access === 'required' && s.state !== 'connected')}
    <section class="server">
      <div class="head">
        <Icon name={s.state === 'offline' ? 'off' : locked ? 'lock' : 'server'} />
        <h2 class="cut name">{shown(s.name)}</h2>
        <span class="muted cut">{#if s.address !== s.name}{shown(s.address)}{/if}</span>
        <span class="status">{status(s)}</span>
        {#if s.state === 'offline'}
          <button class="btn small" onclick={() => app.connect(s)}>{t.retry}</button>
        {:else if locked}
          <button class="btn small primary" onclick={() => app.open({ kind: 'login', server: s })}>{t.signIn}</button>
        {:else if s.state === 'idle'}
          <button class="btn small" onclick={() => app.connect(s)}>{t.connect}</button>
        {/if}
        <button class="tool" aria-haspopup="menu" aria-label="{t.more}: {shown(s.name)}" title={t.more} onclick={(e) => serverMenu(e, s)}><Icon name="more" /></button>
      </div>
      {#if s.error && s.error.code !== 'authRequired' && s.state !== 'connected'}<div class="problem"><ErrorText error={s.error} /></div>{/if}
      {#if s.shares.length}
        <ul>{#each s.shares as l (l.id)}{@render place(l, s.state === 'offline', s.shares)}{/each}</ul>
      {:else if s.state === 'connected'}
        <p class="problem muted">{t.noShares}</p>
      {/if}
    </section>
  {:else}
    {#if app.ready}
      <section><h2>{t.servers}</h2><p class="muted empty">{app.discovering ? t.searching : t.noServers}</p></section>
    {/if}
  {/each}

  <footer>
    <button onclick={() => app.open({ kind: 'help', section: 'about' })} title={t.help.aboutMaker}>
      <img src={logo} alt="" width="40" height="40" /><span>{t.help.madeBy}<small>{t.help.about}</small></span>
    </button>
  </footer>
</div>

<style>
  .page { height: 100%; overflow: auto; padding: 16px 24px 32px; container-type: inline-size; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  h1 { font-size: 20px; line-height: 28px; }
  .buttons { display: flex; gap: 8px; }
  .sum { margin-top: 12px; }
  .sum dl { display: flex; gap: 40px; margin-bottom: 12px; }
  dt { display: flex; align-items: center; gap: 6px; color: var(--ink-2); }
  dd { font-size: 20px; font-weight: 600; line-height: 1.3; }
  .key { width: 10px; height: 10px; border: 1px solid var(--line-2); background: var(--raised); }
  .key.used { background: var(--gauge); border-color: var(--gauge); }
  .sum p { margin-top: 8px; font-size: 12px; }
  section { margin-top: 28px; }
  h2 { font-size: 14px; }
  section > h2 { padding-bottom: 8px; border-bottom: 1px solid var(--line-2); }
  .head { display: flex; align-items: center; gap: 8px; padding-bottom: 6px; border-bottom: 1px solid var(--line-2); min-height: 35px; }
  .head > :global(svg) { color: var(--ink-2); }
  .status { margin-left: auto; white-space: nowrap; color: var(--ink-2); }
  .problem { padding: 10px 0 0 24px; }
  .empty { padding-top: 10px; }

  .place {
    display: grid;
    grid-template-columns: 16px minmax(130px, 1.4fr) minmax(120px, 1.4fr) 210px 150px max-content;
    align-items: center;
    gap: 0 16px;
    min-height: 56px;
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }
  .place > :global(svg) { color: var(--ink-2); }
  .place:hover { background: var(--wash-weak); }
  .place.drop { background: var(--wash); outline: 1px solid var(--accent); }
  .who { min-width: 0; }
  .open { display: block; max-width: 100%; padding: 0; border: 0; background: none; font-weight: 600; text-align: left; }
  .open:hover { color: var(--accent); text-decoration: underline; text-underline-offset: 3px; }
  .address, .note, .scan { font-size: 12px; color: var(--ink-2); }
  .scan { white-space: nowrap; min-width: 0; }
  .bar { padding-bottom: 6px; }
  .figures { display: grid; white-space: nowrap; }
  .unknown { display: flex; align-items: center; gap: 10px; grid-column: span 2; color: var(--ink-2); }
  .full { display: inline-flex; align-items: center; gap: 4px; color: var(--full-ink); font-weight: 600; }
  .off .open, .off .figures { color: var(--ink-2); }
  .spin { display: inline-flex; }
  .spin.on { animation: turn 900ms linear infinite; }
  @keyframes turn { to { rotate: 360deg; } }
  footer { margin-top: 40px; }
  footer button { display: flex; align-items: center; gap: 12px; padding: 4px 8px 4px 4px; margin-left: -4px; border: 0; border-radius: var(--radius); background: none; text-align: left; }
  footer button:hover { background: var(--hover); }
  footer img { display: block; }
  footer small { display: block; width: fit-content; font-size: 12px; color: var(--accent); text-decoration: underline; text-underline-offset: 3px; }
  @container (max-width: 860px) {
    .place { grid-template-columns: 16px minmax(110px, 1fr) minmax(90px, 1fr) 200px max-content; }
    .scan { grid-column: 2 / -1; grid-row: 2; display: flex; gap: 16px; }
    .place > :last-child { grid-column: 5; grid-row: 1; }
    .place { row-gap: 2px; }
  }
</style>
