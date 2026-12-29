<script lang="ts">
  // The scan knows nothing about this folder (made since then), or could not be read.
  import type { ApiError } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { app } from '../lib/state/app.svelte';
  import { explorer } from '../lib/state/explorer.svelte';
  import ErrorText from './ErrorText.svelte';
  let { error }: { error: ApiError } = $props();
</script>

<div>
  {#if error.code === 'notFound'}<p>{i18n.t.scanMissing}</p>{:else}<ErrorText {error} />{/if}
  {#if !app.isOff(explorer.location)}
    <button class="btn" disabled={!!app.scanJob(explorer.location)} onclick={() => app.startScan(explorer.location)}>{i18n.t.rescan}</button>
  {/if}
</div>

<style>
  div { display: grid; justify-items: start; gap: 12px; padding: 24px 18px; }
</style>
