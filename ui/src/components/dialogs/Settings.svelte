<script lang="ts">
  import type { Settings } from '../../lib/api';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';

  const t = $derived(i18n.t);
  const languages = $derived<[Settings['language'], string][]>([['auto', t.auto], ['fr', t.french], ['en', t.english]]);
  const themes = $derived<[Settings['theme'], string][]>([['auto', t.auto], ['light', t.light], ['dark', t.dark]]);
</script>

{#snippet choice<T extends string>(legend: string, name: string, value: T, options: [T, string][], pick: (v: T) => void)}
  <fieldset>
    <legend>{legend}</legend>
    <div class="options">
      {#each options as [option, label] (option)}
        <label class={{ on: option === value }}><input type="radio" {name} checked={option === value} onchange={() => pick(option)} />{label}</label>
      {/each}
    </div>
  </fieldset>
{/snippet}

<Dialog title={t.settings} onsubmit={() => app.close()} width={440}>
  {@render choice(t.language, 'language', app.settings.language, languages, (language) => app.change({ language }))}
  {@render choice(t.theme, 'theme', app.settings.theme, themes, (theme) => app.change({ theme }))}
  <label class="check">
    <input type="checkbox" checked={app.settings.showHidden} onchange={(e) => app.change({ showHidden: e.currentTarget.checked })} />
    {t.hiddenFiles}
  </label>
  <label class="check">
    <input type="checkbox" checked={app.settings.discovery} onchange={(e) => app.change({ discovery: e.currentTarget.checked })} />
    <span>{t.discovery}<small>{t.discoveryHint}</small></span>
  </label>
  <label class="check">
    <input type="checkbox" checked={app.settings.updates} onchange={(e) => app.change({ updates: e.currentTarget.checked })} />
    <span>{t.updateSetting}<small>{t.updateSettingHint}</small></span>
  </label>
  {#snippet actions()}<button class="btn primary" data-first>{t.close}</button>{/snippet}
</Dialog>

<style>
  fieldset { margin: 0; padding: 0; border: 0; }
  legend { padding: 0 0 4px; font-weight: 600; }
  .options { display: flex; flex-wrap: wrap; gap: 6px; }
  .options label { display: flex; align-items: center; gap: 6px; height: 28px; padding: 0 10px 0 8px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); }
  .options .on { border-color: var(--accent); background: var(--wash-weak); }
  input { margin: 0; accent-color: var(--accent); }
  .check { display: flex; gap: 8px; align-items: flex-start; }
  .check input { margin-top: 2px; }
  small { display: block; font-size: 12px; color: var(--ink-2); }
</style>
