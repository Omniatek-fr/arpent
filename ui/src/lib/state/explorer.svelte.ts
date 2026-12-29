import type { ApiError, Entry } from '../api';
import { api, toApiError } from '../backend';
import { i18n } from '../i18n/index.svelte';
import { join, nameOf, parentOf } from '../paths';
import { app, type Item } from './app.svelte';

export type SortKey = 'name' | 'size' | 'files' | 'modified';
export const weight = (e: Entry): number | null => (e.kind === 'dir' ? e.total : e.size);

/** The open folder: its rows, the selection, and what the panels highlight. */
class Explorer {
  location = $state('');
  path = $state('');
  entries = $state.raw<Entry[]>([]);
  loading = $state(false);
  error = $state.raw<ApiError | null>(null);
  sort = $state.raw<{ key: SortKey; down: boolean }>({ key: 'size', down: true });
  /** Changes when the content of the folder may have changed: the panels read again. */
  version = $state(0);

  /** Names of the selected rows. */
  selection = $state.raw<ReadonlySet<string>>(new Set());
  focused = $state<string | null>(null);
  #anchor: string | null = null;
  /** An item below the open folder, picked in the map or in the list of large files. */
  picked = $state.raw<Item | null>(null);
  renaming = $state<string | null>(null);
  #request = 0;

  visible = $derived(app.settings.showHidden ? this.entries : this.entries.filter((e) => !e.hidden));
  hiddenCount = $derived(this.entries.length - this.visible.length);
  rows = $derived.by(() => sorted(this.visible, this.sort.key, this.sort.down));
  #index = $derived(new Map(this.rows.map((e, i) => [e.name, i])));
  weight = $derived(this.visible.reduce((a, e) => a + (weight(e) ?? 0), 0));

  items = $derived.by<Item[]>(() => {
    if (this.picked) return [this.picked];
    return this.rows.filter((e) => this.selection.has(e.name)).map((e) => this.itemOf(e));
  });

  itemOf(e: Entry): Item {
    return {
      target: { location: this.location, path: join(this.path, e.name) },
      name: e.name, kind: e.kind, size: weight(e), addressable: e.addressable,
    };
  }
  indexOf(name: string | null): number {
    return name === null ? -1 : (this.#index.get(name) ?? -1);
  }

  async open(location: string, path: string) {
    // Going up: the folder just left is selected.
    const cameFrom = location === this.location && this.path !== path && parentOf(this.path) === path ? nameOf(this.path) : null;
    this.location = location;
    this.path = path;
    this.entries = [];
    this.renaming = null;
    this.clear();
    if (this.#select) {
      this.selectOnly(this.#select);
      this.#select = null;
    } else if (cameFrom) this.selectOnly(cameFrom);
    await this.#load(false);
  }
  /** Reads again, and keeps the selected rows that still exist. */
  refresh() {
    if (this.location) void this.#load(true);
  }
  reload(): Promise<void> {
    return this.#load(true);
  }
  async #load(again: boolean) {
    const request = ++this.#request;
    const { location, path } = this;
    // A refresh during the first reading leaves nothing to show either.
    this.loading = !again || this.loading;
    this.error = null;
    try {
      const entries = await api.list({ location, path });
      if (request !== this.#request) return;
      this.entries = entries;
      const names = new Set(entries.map((e) => e.name));
      this.selection = new Set([...this.selection].filter((n) => names.has(n)));
      if (this.focused !== null && !names.has(this.focused)) this.focused = null;
    } catch (e) {
      if (request !== this.#request) return;
      const error = toApiError(e);
      if (again && error.code === 'notFound' && path) {
        app.replace({ screen: 'explorer', location, path: parentOf(path) });
        return;
      }
      this.entries = [];
      this.error = error;
    } finally {
      if (request === this.#request) this.loading = false;
    }
    this.version++;
  }

  // --- Selection ---
  #select: string | null = null;
  /** Opens a folder with one of its items selected. */
  show(location: string, path: string) {
    const name = nameOf(path);
    const parent = parentOf(path);
    if (app.view.screen === 'explorer' && this.location === location && this.path === parent) {
      this.selectOnly(name);
      return;
    }
    this.#select = name;
    app.go({ screen: 'explorer', location, path: parent });
  }
  clear() {
    this.selection = new Set();
    this.picked = null;
    this.focused = null;
    this.#anchor = null;
  }
  selectOnly(name: string) {
    this.picked = null;
    this.selection = new Set([name]);
    this.focused = this.#anchor = name;
  }
  toggle(name: string) {
    this.picked = null;
    const next = new Set(this.selection);
    if (!next.delete(name)) next.add(name);
    this.selection = next;
    this.focused = this.#anchor = name;
  }
  selectTo(name: string) {
    this.picked = null;
    const to = this.indexOf(name);
    const from = Math.max(0, this.indexOf(this.#anchor));
    this.selection = new Set(this.rows.slice(Math.min(from, to), Math.max(from, to) + 1).map((e) => e.name));
    this.focused = name;
  }
  selectAll() {
    this.picked = null;
    this.selection = new Set(this.rows.map((e) => e.name));
  }
  /** From a panel: a direct child selects its row, anything deeper is picked apart. */
  pick(item: Item) {
    if (parentOf(item.target.path) === this.path && this.indexOf(item.name) >= 0) {
      this.selectOnly(item.name);
      return;
    }
    this.selection = new Set();
    this.focused = null;
    this.picked = item;
  }
}

function sorted(entries: Entry[], key: SortKey, down: boolean): Entry[] {
  const { collator } = i18n;
  const byName = (a: Entry, b: Entry) => collator.compare(a.name, b.name) || (a.name < b.name ? -1 : 1);
  const sign = down ? -1 : 1;
  if (key === 'name')
    return entries.toSorted((a, b) => Number(b.kind === 'dir') - Number(a.kind === 'dir') || sign * byName(a, b));
  const value = key === 'size' ? weight : key === 'files' ? (e: Entry) => (e.kind === 'dir' ? e.files : 1) : (e: Entry) => e.modified;
  // Unknown values stay together at the top: folders that were not scanned.
  return entries.toSorted((a, b) => {
    const x = value(a);
    const y = value(b);
    if (x === y) return byName(a, b);
    if (x === null) return -1;
    if (y === null) return 1;
    return sign * (x - y);
  });
}

export const explorer = new Explorer();
app.afterJob = () => explorer.refresh();
