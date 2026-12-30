import type { IconName } from '../icons';

export type MenuEntry = { label: string; icon: IconName; keys?: string; disabled?: boolean; danger?: boolean; run: () => void } | null;

class Menu {
  current = $state.raw<{ x: number; y: number; entries: MenuEntry[]; from: Element | null } | null>(null);
  /** `null` entries are separators. */
  open(x: number, y: number, entries: MenuEntry[]) {
    this.current = { x, y, entries, from: document.activeElement };
  }
  under(button: HTMLElement, entries: MenuEntry[]) {
    const box = button.getBoundingClientRect();
    this.open(box.left, box.bottom + 2, entries);
  }
  close() {
    const from = this.current?.from;
    this.current = null;
    if (from instanceof HTMLElement) from.focus({ preventScroll: true });
  }
}
export const menu = new Menu();

/** Gives an element a menu of its own, for the right button and for the keys that open it. */
export const withMenu = (entries: () => MenuEntry[]) => (node: HTMLElement) => {
  const pointer = (e: MouseEvent) => {
    e.preventDefault();
    if (!menu.current) menu.open(e.clientX, e.clientY, entries());
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key !== 'ContextMenu' && !(e.shiftKey && e.key === 'F10')) return;
    // The menu of the open folder does not open as well.
    e.preventDefault();
    menu.under(e.target as HTMLElement, entries());
  };
  node.addEventListener('contextmenu', pointer);
  node.addEventListener('keydown', keys);
  return () => {
    node.removeEventListener('contextmenu', pointer);
    node.removeEventListener('keydown', keys);
  };
};
