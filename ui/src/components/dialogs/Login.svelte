<script lang="ts">
  import { untrack } from 'svelte';
  import type { ApiError, Server } from '../../lib/api';
  import { api, toApiError } from '../../lib/backend';
  import { i18n } from '../../lib/i18n/index.svelte';
  import { shown } from '../../lib/paths';
  import { app } from '../../lib/state/app.svelte';
  import Dialog from '../Dialog.svelte';
  import ErrorText from '../ErrorText.svelte';
  import Icon from '../Icon.svelte';

  let { server, then }: { server: Server; then?: () => void } = $props();
  const t = $derived(i18n.t);
  // The server given is how it was before the attempt that opened this dialog.
  const live = $derived(app.servers.find((s) => s.id === server.id) ?? server);
  // The answer may come after this dialog was closed, and another one opened.
  const mine = app.dialog;
  // svelte-ignore state_referenced_locally
  let username = $state(server.username ?? '');
  let password = $state('');
  let remember = $state(true);
  let visible = $state(false);
  let working = $state(false);
  /** Whether the password goes to the new address or to the one known before. */
  let toNew = $state(true);
  let error = $state.raw<ApiError | null>(null);
  let passwordField = $state<HTMLInputElement>();

  // A password typed before the new address was shown does not go there.
  let shownAt = untrack(() => live.seenAt);
  $effect(() => {
    if (live.seenAt && live.seenAt !== shownAt) password = '';
    shownAt = live.seenAt;
  });

  async function submit() {
    if (working || !username) return;
    working = true;
    error = null;
    try {
      const answer = await api.connectServer(server.id, { username, password, remember, address: toNew ? live.seenAt : null });
      finish(answer.error?.code === 'keyringUnavailable');
    } catch (e) {
      const failure = toApiError(e);
      // The password was accepted, only its storage failed.
      if (failure.code === 'keyringUnavailable') finish(true);
      else {
        error = failure;
        passwordField?.select();
      }
    } finally {
      working = false;
    }
  }
  function finish(notSaved: boolean) {
    const next = then;
    password = '';
    const open = app.dialog === mine;
    if (open) app.close();
    if (notSaved) app.inform(t.errors.keyringUnavailable);
    void app.refreshSpaces();
    if (open) next?.();
  }
</script>

<Dialog title={t.loginTitle(shown(server.name))} onsubmit={submit} width={400}>
  {#if live.seenAt}
    <div class="moved" role="alert">
      <Icon name="warning" />
      <p><strong>{t.serverMoved(shown(live.name), shown(live.address), shown(live.seenAt))}</strong>{#if toNew}<br />{t.serverMovedHint(shown(live.seenAt))}{/if}</p>
    </div>
    <fieldset>
      <label><input type="radio" bind:group={toNew} value={true} />{t.addressNew(shown(live.seenAt))}</label>
      <label><input type="radio" bind:group={toNew} value={false} />{t.addressKnown(shown(live.address))}</label>
    </fieldset>
  {:else}<p class="muted">{shown(live.address)}</p>{/if}
  {#if error}<div class="refused" role="alert"><Icon name="warning" /><ErrorText {error} /></div>{/if}
  <label class="row">
    <span>{t.user}</span>
    <input class="field" bind:value={username} data-first autocomplete="off" autocapitalize="off" spellcheck="false" required />
  </label>
  <div class="row">
    <label for="password">{t.password}</label>
    <div class="secret">
      <input
        id="password" class="field" type={visible ? 'text' : 'password'} bind:value={password} bind:this={passwordField}
        autocomplete="off" autocapitalize="off" spellcheck="false"
      />
      <button type="button" class="tool" aria-pressed={visible} title={visible ? t.hidePassword : t.showPassword} aria-label={t.showPassword} onclick={() => (visible = !visible)}>
        <Icon name={visible ? 'eyeOff' : 'eye'} />
      </button>
    </div>
  </div>
  <label class="check">
    <input type="checkbox" bind:checked={remember} />
    <span>{t.remember}<small>{t.rememberHint}</small></span>
  </label>
  {#snippet actions()}
    <button type="button" class="btn" onclick={() => app.close()}>{t.cancel}</button>
    <button class="btn primary" disabled={working || !username}>{working ? t.signingIn : t.signIn}</button>
  {/snippet}
</Dialog>

<style>
  .row { display: grid; gap: 4px; }
  fieldset { display: grid; gap: 6px; margin: 0; padding: 0; border: 0; }
  fieldset label { display: flex; gap: 8px; align-items: center; overflow-wrap: anywhere; }
  fieldset input { margin: 0; accent-color: var(--accent); }
  .secret { position: relative; }
  .secret .field { padding-right: 34px; }
  .secret .tool { position: absolute; right: 1px; top: 1px; }
  .check { display: flex; gap: 8px; align-items: flex-start; }
  .check input { margin: 2px 0 0; accent-color: var(--accent); }
  small { display: block; font-size: 12px; color: var(--ink-2); }
  .moved { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--full); }
  .moved :global(svg) { margin-top: 1px; color: var(--full-ink); }
  .moved strong { overflow-wrap: anywhere; }
  .refused { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--danger); background: var(--danger-wash); }
  .refused :global(svg) { margin-top: 1px; color: var(--danger); }
</style>
