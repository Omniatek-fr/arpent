<script lang="ts">
  import type { Location } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import { duplicates, fullPath, isOld, keyOf, SIZES, usable } from '../lib/state/duplicates.svelte';
  import Icon from './Icon.svelte';

  const t = $derived(i18n.t);
  const connected = $derived(app.servers.filter((s) => s.state === 'connected' && s.shares.length));
  const chosen = $derived(duplicates.places.length);
  const reason = $derived(!chosen ? t.dup.noPlace : duplicates.blocked);
</script>

{#snippet age(id: string)}
  {const scan = $derived(app.scans[id])}
  <small class="scan">{!scan ? t.dup.neverScanned : isOld(scan) ? t.dup.scannedLong(i18n.age(scan.finishedAt)) : t.scannedAgo(i18n.age(scan.finishedAt))}</small>
{/snippet}

{#snippet place(l: Location)}
  {const ok = $derived(usable(l))}
  <li>
    <label class={{ off: !ok }}>
      <input type="checkbox" disabled={!ok} checked={ok && duplicates.chosen.has(keyOf({ location: l.id, path: '' }))} onchange={(e) => duplicates.choose({ location: l.id, path: '' }, e.currentTarget.checked)} />
      <Icon name={l.kind === 'removable' ? 'usb' : l.kind === 'fixed' ? 'disk' : 'share'} />
      <span class="cut"><span class="name">{shown(l.label)}</span> <small class="name">{shown(l.address)}{l.readOnly ? `, ${t.readOnly.toLowerCase()}` : ''}</small></span>
      {#if ok}{@render age(l.id)}{:else}<small class="scan">{t.signInNeeded}</small>{/if}
    </label>
  </li>
{/snippet}

<form
  onsubmit={(e) => {
    e.preventDefault();
    if (!reason) void duplicates.search(duplicates.params);
  }}
>
  <p>{t.dup.intro}</p>

  <fieldset>
    <legend>{t.dup.where}</legend>
    {#if duplicates.folders.length}
      <ul>
        {#each duplicates.folders as f (keyOf(f))}
          <li>
            <label>
              <input type="checkbox" checked={duplicates.chosen.has(keyOf(f))} onchange={(e) => duplicates.choose(f, e.currentTarget.checked)} />
              <Icon name="folder" /><span class="cut name" title={fullPath(f)}>{fullPath(f)}</span>{@render age(f.location)}
            </label>
          </li>
        {/each}
      </ul>
    {/if}
    <h3>{t.thisComputer}</h3>
    <ul>{#each app.locals as l (l.id)}{@render place(l)}{/each}</ul>
    {#each connected as s (s.id)}
      <h3 class="name">{shown(s.name)}</h3>
      <ul>{#each s.shares as l (l.id)}{@render place(l)}{/each}</ul>
    {/each}
  </fieldset>

  <fieldset>
    <legend>{t.dup.minSize}</legend>
    <div class="options">
      {#each SIZES as size (size)}
        <label class={{ on: duplicates.minSize === size }}><input type="radio" name="size" value={size} bind:group={duplicates.minSize} />{i18n.bytes(size)}</label>
      {/each}
    </div>
  </fieldset>

  <div>
    <label class="switch">
      <input type="checkbox" role="switch" disabled={!duplicates.severalDisks} checked={duplicates.params.across} onchange={(e) => (duplicates.across = e.currentTarget.checked)} />
      <span>{t.dup.across}<small>{duplicates.severalDisks ? t.dup.acrossOff : t.dup.acrossNeeds}</small></span>
    </label>
    {#if duplicates.params.across}
      <div class="warn" role="status"><Icon name="warning" /><p><strong>{t.dup.acrossWarning}</strong><br />{t.dup.acrossWarningMore}</p></div>
    {/if}
  </div>

  <div class="go">
    <button class="btn primary" disabled={!!reason || duplicates.starting}><Icon name="duplicates" size={14} />{t.dup.start}</button>
    <span class="muted">{reason ?? (duplicates.results ? t.dup.replaces : '')}</span>
  </div>
</form>

<style>
  form { display: grid; gap: 20px; max-width: 720px; margin-top: 6px; }
  fieldset { min-width: 0; margin: 0; padding: 0; border: 0; }
  legend { padding: 0 0 6px; font-weight: 600; }
  h3 { margin: 10px 0 2px; font-size: 12px; color: var(--ink-2); }
  li { border-bottom: 1px solid var(--line); }
  li label { display: grid; grid-template-columns: 14px 16px minmax(0, 1fr) auto; align-items: center; gap: 10px; min-height: 32px; padding: 0 8px; }
  li label:hover { background: var(--wash-weak); }
  li :global(svg) { color: var(--ink-2); }
  .off { color: var(--ink-2); }
  small { font-size: 12px; color: var(--ink-2); }
  .cut small { margin-left: 6px; }
  .scan { text-align: right; }
  input { margin: 0; accent-color: var(--accent); }
  .options { display: flex; flex-wrap: wrap; gap: 6px; }
  .options label { display: flex; align-items: center; gap: 6px; height: 28px; padding: 0 10px 0 8px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); }
  .options .on { border-color: var(--accent); background: var(--wash-weak); }
  .switch { display: flex; align-items: flex-start; gap: 8px; }
  .switch input { margin-top: 2px; }
  .switch small { display: block; }
  .warn { display: flex; gap: 8px; margin-top: 10px; padding: 8px 10px; border: 1px solid var(--full); }
  .warn :global(svg) { margin-top: 1px; color: var(--full-ink); }
  .go { display: flex; align-items: center; gap: 12px; }
</style>
