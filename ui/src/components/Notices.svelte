<script lang="ts">
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  import { app } from '../lib/state/app.svelte';
  import ErrorText from './ErrorText.svelte';
  import Icon from './Icon.svelte';
</script>

<div class="notices" aria-live="polite">
  {#if app.busy}<div class="notice">{app.busy}</div>{/if}
  {#if app.update}
    {const update = $derived(app.update)}
    <div class="notice update" role="status">
      <div>
        <p>{i18n.t.updateReady(shown(update.version))}</p>
        <div class="answers">
          <button class="btn small primary" onclick={() => { app.open({ kind: 'update', update }); app.update = null; }}>{i18n.t.updateSee}</button>
          <button class="btn small" onclick={() => app.putOffUpdate()}>{i18n.t.updateLater}</button>
        </div>
      </div>
    </div>
  {/if}
  {#each app.notices as n (n.id)}
    <div class={['notice', { bad: n.error }]} role={n.error ? 'alert' : 'status'}>
      {#if n.error}<Icon name="warning" /><ErrorText error={n.error} text={n.text} />{:else}<p>{n.text}</p>{/if}
      <button class="tool" aria-label={i18n.t.close} title={i18n.t.close} onclick={() => app.dropNotice(n.id)}><Icon name="close" size={12} /></button>
    </div>
  {/each}
</div>

<style>
  .notices { position: absolute; right: 16px; bottom: 16px; z-index: 30; display: grid; gap: 8px; width: min(420px, calc(100vw - 32px)); pointer-events: none; }
  .notice { display: flex; align-items: flex-start; gap: 8px; padding: 10px 6px 10px 12px; border: 1px solid var(--line-2); border-radius: 4px; background: var(--raised); box-shadow: var(--shadow); pointer-events: auto; animation: arrive 180ms cubic-bezier(0.16, 1, 0.3, 1); }
  .update { padding: 12px; }
  .answers { display: flex; gap: 8px; margin-top: 10px; }
  .bad { border-color: var(--danger); }
  .notice > :global(svg) { margin-top: 1px; color: var(--danger); }
  .tool { margin: -5px 0 0 auto; }
  @keyframes arrive { from { transform: translateY(6px); opacity: 0.4; } }
</style>
