<script lang="ts">
  import type { ErrorCode, Skipped } from '../lib/api';
  import { i18n } from '../lib/i18n/index.svelte';
  import { shown } from '../lib/paths';
  /** `texts`: for the errors that mean something else in this operation. */
  let { items, texts = {} }: { items: Skipped[]; texts?: Partial<Record<ErrorCode, string>> } = $props();
  const LIMIT = 200;
</script>

<ul>
  {#each items.slice(0, LIMIT) as item, i (i)}
    <li>
      <span class="name">{shown(item.path)}</span>
      <span class="muted">{texts[item.reason.code] ?? i18n.t.errors[item.reason.code]}</span>
      <details><summary>{i18n.t.details}</summary><code>{item.reason.code}: {shown(item.reason.detail)}</code></details>
    </li>
  {/each}
  {#if items.length > LIMIT}<li class="muted">{i18n.t.others(i18n.number(items.length - LIMIT), items.length - LIMIT === 1)}</li>{/if}
</ul>

<style>
  ul { max-height: 260px; overflow: auto; border: 1px solid var(--line); background: var(--raised); }
  li { display: grid; gap: 2px; padding: 8px 10px; }
  li + li { border-top: 1px solid var(--line); }
  .name { overflow-wrap: anywhere; user-select: text; font-weight: 600; }
  details { font-size: 12px; color: var(--ink-2); }
  summary { width: fit-content; }
  code { user-select: text; overflow-wrap: anywhere; font-size: 12px; }
</style>
