<script lang="ts">
  import type { Snippet } from 'svelte';
  import { app } from '../lib/state/app.svelte';

  let { title, children, actions, onsubmit, width = 460, flush = false, locked = false }: {
    title: string; children: Snippet; actions: Snippet; onsubmit?: () => void; width?: number;
    /** The content reaches the edges and scrolls by itself. */
    flush?: boolean;
    /** Escape does not close: something must not be left alone. */
    locked?: boolean;
  } = $props();
  const id = $props.id();

  function show(node: HTMLDialogElement) {
    const from = document.activeElement;
    node.showModal();
    node.querySelector<HTMLElement>('[data-first]')?.focus();
    return () => {
      node.close();
      if (from instanceof HTMLElement && from.isConnected) from.focus({ preventScroll: true });
    };
  }
</script>

<dialog
  {@attach show}
  style:width="{width}px"
  aria-labelledby={id}
  oncancel={(e) => {
    e.preventDefault();
    if (!locked) app.close();
  }}
>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      onsubmit?.();
    }}
  >
    <h2 {id}>{title}</h2>
    <div class={['body', { flush }]}>{@render children()}</div>
    <div class="actions">{@render actions()}</div>
  </form>
</dialog>

<style>
  dialog {
    max-width: calc(100vw - 32px);
    max-height: calc(100vh - 32px);
    padding: 0;
    border: 1px solid var(--line-2);
    border-radius: 4px;
    background: var(--surface);
    color: var(--ink);
    box-shadow: var(--shadow);
    overflow: hidden;
  }
  dialog[open] { display: flex; animation: arrive 160ms cubic-bezier(0.16, 1, 0.3, 1); }
  dialog::backdrop { background: var(--scrim); }
  @keyframes arrive { from { transform: translateY(6px); opacity: 0.4; } }
  form { display: flex; flex-direction: column; flex: 1; min-width: 0; }
  /* The default answer is visible, even when the dialog opened after a click. */
  .actions :global([data-first]:focus) { outline: 2px solid var(--accent); outline-offset: 1px; }
  h2 { padding: 16px 20px 0; font-size: 16px; line-height: 1.3; overflow-wrap: anywhere; }
  .body { padding: 12px 20px 20px; overflow: auto; display: flex; flex-direction: column; gap: 14px; }
  .body.flush { padding: 14px 0 0; overflow: hidden; }
  .actions { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; padding: 12px 20px; border-top: 1px solid var(--line); background: var(--plane); }
</style>
