<script lang="ts">
  import { tick, untrack } from 'svelte';
  import licence from '../../../../LICENSE?raw';
  import logo from '../../assets/omniatek.jpg';
  import type { ApiError, Category, Link } from '../../lib/api';
  import { api, toApiError } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { app, type HelpSection } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import ErrorText from '../ErrorText.svelte';
  import Icon from '../Icon.svelte';

  let { section = 'start' }: { section?: HelpSection } = $props();
  const t = $derived(i18n.t);
  const h = $derived(t.help);

  const SECTIONS: HelpSection[] = ['start', 'cabinet', 'duplicates', 'safety', 'keys', 'about'];
  let current = $state(untrack(() => section));
  let list: HTMLElement;
  let version = $state('');
  /** A message of the window would be hidden behind this dialog. */
  let problem = $state.raw<{ error: ApiError; text: string } | null>(null);

  api.about().then(
    (a) => (version = a.version),
    (e) => {
      const error = toApiError(e);
      problem = { error, text: h.about + t.colon + t.errors[error.code] };
    },
  );

  async function show(id: HelpSection) {
    current = id;
    problem = null;
    await tick();
    list.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  }
  function tabKeys(e: KeyboardEvent) {
    const at = SECTIONS.indexOf(current);
    const next = { ArrowDown: at + 1, ArrowRight: at + 1, ArrowUp: at - 1, ArrowLeft: at - 1, Home: 0, End: SECTIONS.length - 1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    void show(SECTIONS[(next + SECTIONS.length) % SECTIONS.length]!);
  }
  async function open(link: Link, what: string) {
    problem = null;
    try {
      await api.openLink(link);
    } catch (e) {
      problem = { error: toApiError(e), text: what + t.colon + h.linkFailed };
    }
  }

  // Lines cut at 80 columns in the file follow the width of the dialog here.
  const paragraphs = licence.trim().split(/\r?\n\s*\n/).map((p) => p.replace(/\s*\n\s*/g, ' '));

  const steps = $derived([h.steps.scan, h.steps.server, h.steps.read, h.steps.compress, h.steps.remove]);
  const facts = $derived([
    h.cabinetFacts.thick, h.cabinetFacts.share, h.cabinetFacts.color, h.cabinetFacts.click, h.cabinetFacts.tree, h.cabinetFacts.fresh,
  ]);
  const example = $derived<[string, number, Category][]>([
    [h.exampleItems.films, 0.56, 'video'], [h.exampleItems.photos, 0.27, 'image'],
    [h.exampleItems.backup, 0.15, 'archive'], [h.exampleItems.letters, 0.02, 'document'],
  ]);

  type Keys = { use: string; keys: string[][]; or?: boolean };
  const groups = $derived.by<[string, Keys[]][]>(() => {
    const { keyNames: k, keyUses: u, keyGroups: g } = h;
    return [
      [g.app, [
        { use: u.help, keys: [['F1']] },
        { use: u.settings, keys: [['Ctrl', ',']] },
        { use: u.sidebar, keys: [['Ctrl', 'B']] },
        { use: u.esc, keys: [[k.esc]] },
      ]],
      [g.move, [
        { use: u.back, keys: [['Alt', '←'], ['Alt', '→']] },
        { use: u.up, keys: [['Alt', '↑'], [k.backspace]], or: true },
        { use: u.open, keys: [[k.enter]] },
        { use: u.tree, keys: [['←'], ['→']] },
        { use: u.arrows, keys: [['↑'], ['↓']] },
        { use: u.pages, keys: [[k.pageUp], [k.pageDown]] },
        { use: u.ends, keys: [[k.home], [k.end]] },
        { use: u.jump, keys: [[k.letters]] },
        { use: u.refresh, keys: [['F5'], ['Ctrl', 'R']], or: true },
      ]],
      [g.select, [
        { use: u.extend, keys: [[k.shift, '↑'], [k.shift, '↓']] },
        { use: u.walk, keys: [['Ctrl', '↑'], ['Ctrl', '↓']] },
        { use: u.toggle, keys: [[k.space]] },
        { use: u.all, keys: [['Ctrl', 'A']] },
      ]],
      [g.act, [
        { use: u.copy, keys: [['Ctrl', 'C']] },
        { use: u.cut, keys: [['Ctrl', 'X']] },
        { use: u.paste, keys: [['Ctrl', 'V']] },
        { use: u.rename, keys: [['F2']] },
        { use: u.folder, keys: [['Ctrl', k.shift, 'N']] },
        { use: u.remove, keys: [[k.del]] },
        { use: u.forever, keys: [[k.shift, k.del]] },
        { use: u.menu, keys: [[k.menu], [k.shift, 'F10']], or: true },
      ]],
    ];
  });

  // The answer may come after this dialog was closed.
  const mine = app.dialog;
  let checking = $state(false);
  let checked = $state('');
  async function check() {
    checking = true;
    checked = '';
    try {
      const update = await api.checkUpdate(true);
      if (!update) checked = t.updateNone;
      const here = app.dialog === mine;
      if (update && here) app.open({ kind: 'update', update });
      // Closed meanwhile: the message in the window gives the answer.
      app.update = here ? null : update;
    } catch (e) {
      const { code } = toApiError(e);
      checked = code === 'unreachable' ? t.updateOffline : code === 'notFound' ? t.updateNoInfo : t.errors[code];
    }
    checking = false;
  }
</script>

{#snippet factList(items: { title: string; text: string }[])}
  <dl class="facts">
    {#each items as f (f.title)}<div><dt>{f.title}</dt><dd>{f.text}</dd></div>{/each}
  </dl>
{/snippet}

<Dialog title={h.title} onsubmit={() => app.close()} width={900} flush>
  <div class="help">
    <div class="list" role="tablist" tabindex="-1" aria-label={h.sections} aria-orientation="vertical" bind:this={list} onkeydown={tabKeys}>
      {#each SECTIONS as id (id)}
        <button
          type="button" role="tab" id="help-{id}" aria-controls="help-panel" aria-selected={current === id} tabindex={current === id ? 0 : -1}
          data-first={current === id ? '' : undefined} onclick={() => show(id)}
        >{h[id]}</button>
      {/each}
    </div>

    {#key current}
      <!-- Without a focus of its own, the text could not be scrolled with the keyboard. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="panel" id="help-panel" role="tabpanel" tabindex="0" aria-labelledby="help-{current}">
        {#if current === 'start'}
          <h3>{h.start}</h3>
          <p>{h.startIntro}</p>
          <ol class="steps">
            {#each steps as step, i (i)}
              <li>
                <span class="mark" aria-hidden="true">{i18n.number(i + 1)}</span>
                <h4>{step.title}</h4>
                <p>{step.text}</p>
                {#if 'text2' in step}<p>{step.text2}</p>{/if}
                {#if 'more' in step}<p><button type="button" class="link" onclick={() => show('cabinet')}>{step.more}</button></p>{/if}
              </li>
            {/each}
          </ol>
        {:else if current === 'cabinet'}
          <h3>{h.cabinet}</h3>
          <p>{h.cabinetIntro}</p>
          <div class="reading">
            <figure>
              <ul>
                {#each example as [name, share, category], i (category)}
                  <li style:--cat="var(--shade-{Math.min(7, i * 2)})" style:flex-grow={share * 100}>
                    <span>{name}<small>{t.categories[category]}</small></span><b>{i18n.percent(share)}</b>
                  </li>
                {/each}
              </ul>
              <figcaption>{h.example}</figcaption>
            </figure>
            {@render factList(facts)}
          </div>
        {:else if current === 'duplicates'}
          <h3>{h.duplicates}</h3>
          <p>{h.duplicatesIntro}</p>
          {@render factList(h.duplicatesFacts)}
        {:else if current === 'safety'}
          <h3>{h.safety}</h3>
          <h4 class="part">{h.files}</h4>
          {@render factList(h.safetyFacts)}
          <h4 class="part">{h.passwords}</h4>
          {@render factList(h.passwordFacts)}
        {:else if current === 'keys'}
          <h3>{h.keys}</h3>
          {#each groups as [name, rows] (name)}
            <table>
              <caption>{name}</caption>
              <tbody>
                {#each rows as row (row.use)}
                  <tr>
                    <th scope="row">{row.use}</th>
                    <td>
                      {#each row.keys as combination, i (i)}{#if i}<span class={['or', { pair: !row.or }]}>{row.or ? h.or : ','}</span>{/if}<span class="combination">{#each combination as key, j (j)}{#if j}<span class="plus">+</span>{/if}<kbd>{key}</kbd>{/each}</span>
                      {/each}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/each}
        {:else}
          <div class="maker">
            <img src={logo} alt="Omniatek, Innovons ensemble" width="152" height="152" />
            <div>
              <h3>Arpent</h3>
              <p class="version">{version ? h.version(version) : '\u00a0'}</p>
              <p class="update" role="status">
                <button type="button" class="link" disabled={checking} onclick={check}>{checking ? t.updateChecking : t.updateCheck}</button>
                {#if checked}<span class="muted">{checked}</span>{/if}
              </p>
              <p class="made">{h.madeBy}</p>
              <p class="muted">© 2026 Omniatek</p>
              <button type="button" class="btn" title={h.siteHint} onclick={() => open('omniatek', h.site)}>{h.site}<Icon name="external" size={14} /></button>
            </div>
          </div>
          <div class="links">
            <button type="button" class="link" onclick={() => open('issues', h.issues)}>{h.issues}</button>
            <button type="button" class="link" onclick={() => open('source', h.source)}>{h.source}</button>
          </div>
          <h4 class="part">{h.licence}</h4>
          <p>{h.licenceMeaning} {h.licenceLanguage}</p>
          <div class="licence" lang="en">{#each paragraphs as p, i (i)}<p>{p}</p>{/each}</div>
          <h4 class="part">{h.components}</h4>
          <p>{h.componentsMeaning}</p>
          <p><button type="button" class="link" onclick={() => open('components', h.components)}>{h.componentsOpen}</button></p>
        {/if}
      </div>
    {/key}
    {#if problem}<div class="problem" role="alert"><Icon name="warning" /><ErrorText error={problem.error} text={problem.text} /></div>{/if}
  </div>
  {#snippet actions()}<button class="btn primary">{t.close}</button>{/snippet}
</Dialog>

<style>
  .update { display: flex; flex-wrap: wrap; gap: 4px 12px; }
  .help { display: grid; grid-template: minmax(0, 1fr) auto / 236px minmax(0, 1fr); height: min(620px, 100vh - 150px); border-top: 1px solid var(--line); }
  .list { display: flex; flex-direction: column; gap: 2px; padding: 12px 8px; overflow: auto; background: var(--plane); border-right: 1px solid var(--line); }
  [role='tab'] { flex: none; min-height: 32px; padding: 4px 12px; border: 0; border-radius: var(--radius); background: none; text-align: left; }
  [role='tab']:hover { background: var(--hover); }
  [role='tab'][aria-selected='true'] { background: var(--wash); font-weight: 600; }

  .panel { padding: 20px 32px 32px; overflow: auto; font-size: 14px; line-height: 1.5; user-select: text; }
  .panel:focus-visible { outline-offset: -2px; }
  .panel p, dd { max-width: 66ch; text-wrap: pretty; }
  h3 { margin-bottom: 8px; font-size: 20px; line-height: 1.3; }
  h4 { margin: 0; font-size: 14px; font-weight: 600; }
  .part { margin: 28px 0 8px; font-size: 16px; }
  h3 + .part { margin-top: 16px; }

  /* A traverse: stations along a measured line. */
  .steps { margin-top: 20px; }
  .steps li { position: relative; padding: 0 0 20px 44px; }
  .steps li:last-child { padding-bottom: 0; }
  .steps li:not(:last-child)::before { content: ''; position: absolute; left: 12px; top: 26px; bottom: 0; border-left: 1px solid var(--line-2); }
  .mark { position: absolute; left: 0; top: -2px; width: 25px; height: 25px; border: 1px solid var(--accent); border-radius: 50%; color: var(--accent); font-size: 13px; font-weight: 600; line-height: 23px; text-align: center; }
  .steps p { margin-top: 4px; }

  .reading { display: grid; grid-template-columns: 216px minmax(0, 1fr); gap: 28px; margin-top: 20px; }
  .reading .facts { margin-top: -10px; }
  figure { margin: 0; }
  figure ul { display: flex; flex-direction: column; gap: 3px; height: 300px; padding: 3px; border: 1px solid var(--line-2); background: var(--plane); }
  figure li { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: 26px; flex-basis: 0; padding: 0 10px; background: linear-gradient(var(--cat), var(--cat)) left / 6px 100% no-repeat, color-mix(in srgb, var(--cat) 26%, var(--surface)); font-size: 13px; line-height: 1.3; padding-left: 16px; }
  figure small { display: block; font-size: 12px; }
  figure li:last-child small { display: none; }
  figcaption { margin-top: 6px; font-size: 12px; color: var(--ink-2); }

  .facts > div { padding: 10px 0; }
  .facts > div + div { border-top: 1px solid var(--line); }
  dt { font-weight: 600; }

  table { width: 100%; margin-top: 20px; border-collapse: collapse; }
  caption { padding-bottom: 6px; font-weight: 600; text-align: left; border-bottom: 1px solid var(--line-2); }
  th, td { padding: 5px 0; border-bottom: 1px solid var(--line); text-align: left; font-weight: 400; vertical-align: middle; }
  th { padding-right: 16px; }
  td { width: 44%; }
  .combination { display: inline-flex; align-items: center; gap: 4px; white-space: nowrap; }
  kbd { min-width: 24px; padding: 1px 7px; border: 1px solid var(--line-2); border-radius: var(--radius); background: var(--raised); font: inherit; font-size: 12px; line-height: 18px; text-align: center; }
  .plus, .or { color: var(--ink-2); font-size: 12px; }
  .or { margin: 0 8px; }
  .or.pair { margin: 0 8px 0 3px; }

  .maker { display: flex; align-items: center; gap: 24px; }
  .maker img { flex: none; border: 1px solid var(--line); }
  .maker h3 { margin: 0; font-size: 24px; }
  .version { color: var(--ink-2); }
  .made { margin-top: 10px; font-weight: 600; }
  .maker .btn { margin-top: 12px; }
  .links { display: flex; flex-wrap: wrap; gap: 8px 24px; margin-top: 20px; }
  .licence { display: grid; gap: 10px; margin-top: 12px; padding: 14px 16px; border: 1px solid var(--line-2); background: var(--raised); font-size: 13px; }
  .problem { grid-column: 1 / -1; display: flex; gap: 8px; padding: 10px 20px; border-top: 1px solid var(--danger); }
  .problem > :global(svg) { margin-top: 1px; color: var(--danger); }

  @media (max-width: 720px) {
    .help { grid-template: auto minmax(0, 1fr) auto / minmax(0, 1fr); }
    .list { flex-direction: row; flex-wrap: wrap; border: 0; border-bottom: 1px solid var(--line); }
    .panel { padding: 16px 20px 24px; }
    .reading { grid-template-columns: minmax(0, 1fr); }
    .maker { flex-wrap: wrap; }
  }
</style>
