<script lang="ts">
  import type { ApiError } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  let { error, text }: { error: ApiError; text?: string } = $props();
</script>

<div class="error">
  <p>{text ?? i18n.t.errors[error.code]}</p>
  <details>
    <summary>{i18n.t.details}</summary>
    <code>{error.code}: {shown(error.detail)}{error.path ? ` (${shown(error.path)})` : ''}</code>
  </details>
</div>

<style>
  .error { min-width: 0; }
  p { max-width: 65ch; }
  details { margin-top: 4px; color: var(--ink-2); font-size: 12px; }
  summary { width: fit-content; }
  code { display: block; margin-top: 4px; font-size: 12px; user-select: text; overflow-wrap: anywhere; white-space: pre-wrap; }
</style>
