// Drag and drop with pointer events: the same behaviour in every web view, and no
// conflict with the file drop of the window.
import type { Target } from '../api';
import { dropEffect, transfer } from './actions.svelte';
import { app, type Item } from './app.svelte';

const THRESHOLD = 6;

class Drag {
  items = $state.raw<Item[] | null>(null);
  x = $state(0);
  y = $state(0);
  destination = $state.raw<Target | null>(null);
  effect = $state<'copy' | 'move' | null>(null);

  /** From a pointer press on an item. `items` is read when the drag really starts. */
  arm(press: PointerEvent, items: () => Item[]) {
    if (press.button !== 0 || press.pointerType === 'touch') return;
    const move = (e: PointerEvent) => {
      if (!this.items) {
        if (Math.hypot(e.clientX - press.clientX, e.clientY - press.clientY) < THRESHOLD) return;
        const dragged = items().filter((i) => i.addressable);
        if (!dragged.length) return end();
        this.items = dragged;
        app.hold = true;
      }
      e.preventDefault();
      this.x = e.clientX;
      this.y = e.clientY;
      const over = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('[data-drop]');
      const next = over ? { location: over.dataset.drop!, path: over.dataset.path ?? '' } : null;
      if (next?.location !== this.destination?.location || next?.path !== this.destination?.path) this.destination = next;
      this.effect = next && dropEffect(this.items, next);
    };
    const end = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', up);
      removeEventListener('pointercancel', end);
      removeEventListener('keydown', key, true);
      if (this.items) app.hold = false;
      this.items = this.destination = this.effect = null;
    };
    const up = () => {
      const { items: dragged, destination, effect } = this;
      if (dragged) {
        // The click that follows the drop is not a click on a row.
        addEventListener('click', stop, { capture: true, once: true });
        setTimeout(() => removeEventListener('click', stop, { capture: true }), 0);
      }
      end();
      if (dragged && destination && effect) void transfer(effect, dragged, destination);
    };
    const stop = (e: Event) => e.stopPropagation();
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || !this.items) return;
      e.stopPropagation();
      end();
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', up);
    addEventListener('pointercancel', end);
    addEventListener('keydown', key, true);
  }
  over(location: string, path = ''): boolean {
    return !!this.effect && this.destination?.location === location && this.destination.path === path;
  }
}
export const drag = new Drag();
