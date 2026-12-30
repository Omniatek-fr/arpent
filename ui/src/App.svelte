<script lang="ts">
  import ContextMenu from './components/ContextMenu.svelte';
  import Duplicates from './components/Duplicates.svelte';
  import DragGhost from './components/DragGhost.svelte';
  import Explorer from './components/Explorer.svelte';
  import Notices from './components/Notices.svelte';
  import Overview from './components/Overview.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import Tray from './components/Tray.svelte';
  import AddServer from './components/dialogs/AddServer.svelte';
  import Compress from './components/dialogs/Compress.svelte';
  import Delete from './components/dialogs/Delete.svelte';
  import EmptyAside from './components/dialogs/EmptyAside.svelte';
  import Forget from './components/dialogs/Forget.svelte';
  import ForgetAside from './components/dialogs/ForgetAside.svelte';
  import Help from './components/dialogs/Help.svelte';
  import Quit from './components/dialogs/Quit.svelte';
  import Update from './components/dialogs/Update.svelte';
  import Login from './components/dialogs/Login.svelte';
  import SetAside from './components/dialogs/SetAside.svelte';
  import SettingsDialog from './components/dialogs/Settings.svelte';
  import SkippedItems from './components/dialogs/SkippedItems.svelte';
  import Source from './components/dialogs/Source.svelte';
  import Transfer from './components/dialogs/Transfer.svelte';
  import { i18n } from './lib/i18n/index.svelte';
  import { app } from './lib/state/app.svelte';
  import { duplicates } from './lib/state/duplicates.svelte';

  duplicates.start();
  void app.start();

  $effect(() => {
    document.documentElement.dataset.theme = app.dark ? 'dark' : 'light';
  });
  $effect(() => {
    document.documentElement.lang = i18n.lang;
  });

  function onkeydown(e: KeyboardEvent) {
    // Some web views open their own help with this key.
    if (e.key === 'F1') e.preventDefault();
    if (app.dialog) return;
    if (e.key === 'F1') app.open({ kind: 'help' });
    else if (e.altKey && e.key === 'ArrowLeft') app.back();
    else if (e.altKey && e.key === 'ArrowRight') app.forward();
    else if ((e.ctrlKey || e.metaKey) && e.key === ',') app.open({ kind: 'settings' });
    else return;
    e.preventDefault();
  }
  // Side buttons of the mouse.
  function onmouseup(e: MouseEvent) {
    if (app.dialog || (e.button !== 3 && e.button !== 4)) return;
    e.preventDefault();
    if (e.button === 3) app.back();
    else app.forward();
  }
</script>

<svelte:window {onkeydown} {onmouseup} oncontextmenu={(e) => { if (!(e.target instanceof HTMLInputElement)) e.preventDefault(); }} />

<div class="app">
  <div class="main">
    <Sidebar />
    <main>
      {#if app.view.screen === 'storage'}<Overview />{:else if app.view.screen === 'duplicates'}<Duplicates />{:else}<Explorer location={app.view.location} path={app.view.path} />{/if}
    </main>
    <Notices />
  </div>
  <Tray />
</div>
<ContextMenu />
<DragGhost />

{#if app.dialog}
  {#key app.dialog}
    {const d = $derived(app.dialog)}
    {#if d.kind === 'login'}<Login server={d.server} then={d.then} />
    {:else if d.kind === 'addServer'}<AddServer />
    {:else if d.kind === 'forget'}<Forget server={d.server} />
    {:else if d.kind === 'quit'}<Quit running={d.running} />
    {:else if d.kind === 'settings'}<SettingsDialog />
    {:else if d.kind === 'update'}<Update update={d.update} />
    {:else if d.kind === 'help'}<Help section={d.section} />
    {:else if d.kind === 'delete'}<Delete items={d.items} permanent={d.permanent} />
    {:else if d.kind === 'transfer'}<Transfer operation={d.operation} sources={d.sources} destination={d.destination} check={d.check} done={d.done} />
    {:else if d.kind === 'compress'}<Compress item={d.item} />
    {:else if d.kind === 'source'}<Source job={d.job} />
    {:else if d.kind === 'setAside'}<SetAside request={d.request} plan={d.plan} keep={d.keep} />
    {:else if d.kind === 'emptyAside'}<EmptyAside batch={d.batch} />
    {:else if d.kind === 'forgetAside'}<ForgetAside batch={d.batch} />
    {:else}<SkippedItems items={d.items} job={d.job} />{/if}
  {/key}
{/if}

<style>
  .app { height: 100%; display: flex; flex-direction: column; }
  .main { position: relative; flex: 1; min-height: 0; display: flex; }
  main { flex: 1; min-width: 0; background: var(--surface); border-left: 1px solid var(--line); }
</style>
