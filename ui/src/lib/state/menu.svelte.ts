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
