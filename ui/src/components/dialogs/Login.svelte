<script lang="ts">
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
  // svelte-ignore state_referenced_locally
  let username = $state(server.username ?? '');
  let password = $state('');
  let remember = $state(true);
  let visible = $state(false);
  let working = $state(false);
  let error = $state.raw<ApiError | null>(null);
  let passwordField: HTMLInputElement;

  async function submit() {
    if (working || !username) return;
    working = true;
    error = null;
    try {
      const answer = await api.connectServer(server.id, { username, password, remember });
      finish(answer.error?.code === 'keyringUnavailable');
    } catch (e) {
      const failure = toApiError(e);
      // The password was accepted, only its storage failed.
      if (failure.code === 'keyringUnavailable') finish(true);
      else {
        error = failure;
        passwordField.select();
      }
    } finally {
      working = false;
    }
  }
  function finish(notSaved: boolean) {
    const next = then;
    password = '';
    app.close();
    if (notSaved) app.inform(t.errors.keyringUnavailable);
    void app.refreshSpaces();
    next?.();
  }
</script>

<Dialog title={t.loginTitle(shown(server.name))} onsubmit={submit} width={400}>
  <p class="muted">{shown(server.address)}</p>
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
  .secret { position: relative; }
  .secret .field { padding-right: 34px; }
  .secret .tool { position: absolute; right: 1px; top: 1px; }
  .check { display: flex; gap: 8px; align-items: flex-start; }
  .check input { margin: 2px 0 0; accent-color: var(--accent); }
  small { display: block; font-size: 12px; color: var(--ink-2); }
  .refused { display: flex; gap: 8px; padding: 8px 10px; border: 1px solid var(--danger); background: var(--danger-wash); }
  .refused :global(svg) { margin-top: 1px; color: var(--danger); }
</style>
