<script lang="ts">
  import { menu } from '../lib/state/menu.svelte';
  import Icon from './Icon.svelte';

  function place(node: HTMLElement) {
    const { x, y } = menu.current!;
    const box = node.getBoundingClientRect();
    node.style.left = `${Math.max(4, Math.min(x, innerWidth - box.width - 4))}px`;
    node.style.top = `${Math.max(4, Math.min(y, innerHeight - box.height - 4))}px`;
    node.querySelector<HTMLElement>('button:not(:disabled)')?.focus();
  }
  function onkeydown(e: KeyboardEvent) {
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('button:not(:disabled)')];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'ArrowDown') items[(at + 1) % items.length]?.focus();
    else if (e.key === 'ArrowUp') items.at(at - 1)?.focus();
    else if (e.key === 'Home') items[0]?.focus();
    else if (e.key === 'End') items.at(-1)?.focus();
    else if (e.key === 'Escape' || e.key === 'Tab') menu.close();
    else return e.stopPropagation();
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<svelte:window onblur={() => menu.current && menu.close()} onresize={() => menu.current && menu.close()} />

{#if menu.current}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="screen" onpointerdown={() => menu.close()}></div>
  {#key menu.current}
    <div class="menu" role="menu" tabindex="-1" {@attach place} {onkeydown}>
      {#each menu.current.entries as entry, i (i)}
        {#if entry}
          <button
            role="menuitem" disabled={entry.disabled} class={{ danger: entry.danger }}
            onclick={() => {
              menu.close();
              entry.run();
            }}
          >
            <Icon name={entry.icon} /><span>{entry.label}</span>{#if entry.keys}<kbd>{entry.keys}</kbd>{/if}
          </button>
        {:else}<hr />{/if}
      {/each}
    </div>
  {/key}
{/if}

<style>
  .screen { position: fixed; inset: 0; z-index: 40; }
  .menu { position: fixed; z-index: 41; min-width: 220px; padding: 4px; border: 1px solid var(--line-2); border-radius: 4px; background: var(--raised); box-shadow: var(--shadow); }
  button { display: flex; align-items: center; gap: 10px; width: 100%; height: 28px; padding: 0 10px; border: 0; border-radius: 2px; background: none; text-align: left; white-space: nowrap; }
  button :global(svg) { color: var(--ink-2); }
  button:hover:not(:disabled), button:focus-visible { background: var(--wash); outline: none; }
  button:disabled { color: var(--ink-3); opacity: 0.7; }
  .danger { color: var(--danger); }
  .danger :global(svg) { color: inherit; }
  kbd { margin-left: auto; padding-left: 24px; font: inherit; font-size: 12px; color: var(--ink-2); }
  hr { margin: 4px 0; border: 0; border-top: 1px solid var(--line); }
</style>
