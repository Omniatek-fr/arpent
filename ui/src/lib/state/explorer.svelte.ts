import type { ApiError, Entry } from '../api';
import { api, toApiError } from '../backend';
import { i18n } from '../i18n/index.svelte';
import { isWithin, join, nameOf, parentOf, shown } from '../paths';
import { app, type Item } from './app.svelte';

export type SortKey = 'name' | 'size' | 'files' | 'modified';
export const weight = (e: Entry): number | null => (e.kind === 'dir' ? e.total : e.size);

/** An item of the table. */
export interface Row {
  /** Its path, made unique for the names that the system cannot refer to. */
  id: string;
  path: string;
  entry: Entry;
  /** 0 in the open folder, 1 in a folder opened in place, and so on. */
  depth: number;
  /** Share of the folder that holds it; `null` if a size is unknown. */
  share: number | null;
}
/** What a folder holds that the table does not show: its hidden items. */
export interface Rest {
  count: number;
  /** Sum of the known sizes; `null` if none is known. */
  size: number | null;
  /** False when the size of a hidden folder is unknown: `size` is then a lower bound. */
  exact: boolean;
  /** `null` if the number of files of a hidden folder is unknown. */
  files: number | null;
  share: number | null;
}
/** Below a folder opened in place, when it has no item to show, and last in a folder that hides some. */
export interface Note {
  id: string; path: string; entry: null; depth: number;
  why: 'reading' | 'empty' | 'hidden' | ApiError;
  rest: Rest | null;
}
export type Line = Row | Note;
interface Level { rows: Row[]; rest: Rest | null }
/** Content of a folder opened in place. `entries` is `null` while the first reading is slow. */
interface Branch { entries: Entry[] | null; error: ApiError | null }
interface Sort { key: SortKey; down: boolean }

const READINGS = 4;
const SLOW = 250;

/** The open folder: its rows, the folders opened in place, the selection, and what the panels show. */
class Explorer {
  location = $state('');
  path = $state('');
  entries = $state.raw<Entry[]>([]);
  loading = $state(false);
  error = $state.raw<ApiError | null>(null);
  sort = $state.raw<Sort>({ key: 'size', down: true });
  /** Changes when the content of the folder may have changed: the panels read again. */
  version = $state(0);

  /** Folders opened in place, by path. A folder closed above them keeps them here. */
  opened = $state.raw<ReadonlySet<string>>(new Set());
  #branches = $state.raw<ReadonlyMap<string, Branch>>(new Map());

  /** Identifiers of the selected rows. */
  selection = $state.raw<ReadonlySet<string>>(new Set());
  focused = $state<string | null>(null);
  #anchor: string | null = null;
  /** An item without a row of its own, picked in a panel. */
  picked = $state.raw<Item | null>(null);
  /** Folder that the panels keep, whatever the selection. */
  #kept = $state<string | null>(null);
  /** Identifier of the row that is being renamed. */
  renaming = $state<string | null>(null);
  #request = 0;

  tree = $derived(app.settings.tree);
  visible = $derived(this.#shown(this.entries));
  hiddenCount = $derived(this.entries.length - this.visible.length);
  /** The hidden items of the open folder, when none is shown. */
  rest = $derived(app.settings.showHidden ? null : restOf(this.entries.filter((e) => e.hidden)));
  lines = $derived.by(() => {
    const level = this.#level(this.entries, this.path, 0);
    const out: Line[] = [];
    this.#unfold(level, this.path, 0, out);
    return out;
  });
  #index = $derived(new Map(this.lines.map((l, i) => [l.id, i])));

  /** Selected items, in the order of the table. */
  chosen = $derived.by<Item[]>(() => {
    if (this.picked) return [this.picked];
    const at = [...this.selection].map((id) => this.indexOf(id)).filter((i) => i >= 0).sort((a, b) => a - b);
    return at.flatMap((i) => {
      const line = this.lines[i]!;
      return line.entry ? [this.itemOf(line)] : [];
    });
  });
  /** What an operation receives: an item inside a selected folder goes with that folder. */
  items = $derived.by<Item[]>(() => {
    let last: Item | null = null;
    return this.chosen.filter((item) => {
      if (last && isWithin(item.target.path, last.target.path) && item.target.path !== last.target.path) return false;
      last = item;
      return true;
    });
  });
  /** The folder that the panels show: the only one selected, otherwise the open one. */
  viewed = $derived.by(() => {
    if (this.#kept !== null) return this.#kept;
    const [item] = this.chosen;
    return this.chosen.length === 1 && item!.kind === 'dir' && item!.addressable ? item!.target.path : this.path;
  });

  itemOf(row: Row): Item {
    const { entry } = row;
    return {
      target: { location: this.location, path: row.path },
      name: entry.name, kind: entry.kind, size: weight(entry), addressable: entry.addressable,
    };
  }
  indexOf(id: string | null): number {
    return id === null ? -1 : (this.#index.get(id) ?? -1);
  }
  rowOf(id: string | null): Row | undefined {
    const line = this.lines[this.indexOf(id)];
    return line?.entry ? line : undefined;
  }
  /** The closest folder in the table that holds a path. */
  holderOf(path: string): string | null {
    for (let p = parentOf(path); p && p !== this.path; p = parentOf(p)) if (this.#index.has(p)) return p;
    return null;
  }

  // --- Rows ---
  #shown(entries: Entry[]): Entry[] {
    return app.settings.showHidden ? entries : entries.filter((e) => !e.hidden);
  }
  /** Sorted rows of a folder: opening one folder must not sort the others again. */
  #levels = new WeakMap<Entry[], Level & { sort: Sort; hidden: boolean; path: string; depth: number; collator: Intl.Collator }>();
  #level(entries: Entry[], path: string, depth: number): Level {
    const { sort } = this;
    const { collator } = i18n;
    const hidden = app.settings.showHidden;
    const known = this.#levels.get(entries);
    if (known && known.sort === sort && known.hidden === hidden && known.path === path && known.depth === depth && known.collator === collator)
      return known;
    const seen = this.#shown(entries);
    const rest = hidden ? null : restOf(entries.filter((e) => e.hidden));
    // The hidden items count in the whole, so that the bars of the rows and of their line compare.
    const whole = seen.reduce((a, e) => a + (weight(e) ?? 0), rest?.size ?? 0);
    const rows = sorted(seen, sort.key, sort.down).map((entry, i): Row => {
      const at = join(path, entry.name);
      const size = weight(entry);
      return { id: entry.addressable ? at : `${at}\0${i}`, path: at, entry, depth, share: size !== null && whole ? size / whole : null };
    });
    if (rest && whole && rest.size !== null) rest.share = rest.size / whole;
    const level = { rows, rest, sort, hidden, path, depth, collator };
    this.#levels.set(entries, level);
    return level;
  }
  /** The rows of a level, each followed by what is opened under it; the hidden items come last. */
  #unfold(level: Level, path: string, depth: number, out: Line[]) {
    for (const row of level.rows) {
      out.push(row);
      if (!this.isOpen(row)) continue;
      const branch = this.#branches.get(row.path);
      if (!branch) continue;
      const inside = branch.entries ? this.#level(branch.entries, row.path, row.depth + 1) : null;
      if (inside?.rows.length) this.#unfold(inside, row.path, row.depth + 1, out);
      else out.push({ id: `${row.path}\0`, path: row.path, entry: null, depth: row.depth + 1, why: branch.error ?? (branch.entries ? 'empty' : 'reading'), rest: inside?.rest ?? null });
    }
    // A folder with nothing else to show keeps its message.
    if (level.rest && level.rows.length) out.push({ id: `${path}\0hidden`, path, entry: null, depth, why: 'hidden', rest: level.rest });
  }

  async open(location: string, path: string) {
    // Going up: the folder just left is selected.
    const cameFrom = location === this.location && this.path !== path && parentOf(this.path) === path ? this.path : null;
    if (location !== this.location) this.opened = new Set();
    this.location = location;
    this.path = path;
    this.entries = [];
    this.#branches = new Map();
    this.renaming = null;
    this.clear();
    const select = this.#select ?? cameFrom;
    this.#select = null;
    // Not chosen by the user: the panels show the folder that opens.
    if (select) this.selectOnly(select, path);
    await this.#load(false, select);
  }
  /** Reads again, and keeps the selected rows that still exist. */
  refresh() {
    if (this.location) void this.#load(true);
  }
  reload(): Promise<void> {
    return this.#load(true);
  }
  async #load(again: boolean, select: string | null = null) {
    const request = ++this.#request;
    const { location, path } = this;
    // A refresh during the first reading leaves nothing to show either.
    this.loading = !again || this.loading;
    this.error = null;
    try {
      const entries = await api.list({ location, path });
      if (request !== this.#request) return;
      this.entries = entries;
      this.#forget(path, entries);
    } catch (e) {
      if (request !== this.#request) return;
      const error = toApiError(e);
      // From another screen, the folder is no longer the current one: nothing to replace.
      if (again && error.code === 'notFound' && path && app.view.screen === 'explorer') {
        app.replace({ screen: 'explorer', location, path: parentOf(path) });
        return;
      }
      this.entries = [];
      this.error = error;
    } finally {
      if (request === this.#request) this.loading = false;
    }
    this.version++;
    if (this.tree) await this.#fill(this.entries, path);
    if (request !== this.#request) return;
    this.#prune();
    if (again) await this.#recheck();
    else if (select) this.#reveal(select);
  }
  /** What a panel picked has no row that would tell that it is gone. */
  async #recheck() {
    const { location, picked } = this;
    const kept = this.#kept;
    const exists = async (path: string) => {
      if (!path || path === this.path || this.#index.has(path)) return true;
      const parent = parentOf(path);
      const same = (e: Entry) => e.addressable && e.name === nameOf(path);
      if (parent === this.path || this.#branches.get(parent)?.entries) return this.entriesOf(parent).some(same);
      try {
        return (await api.list({ location, path: parent })).some(same);
      } catch (e) {
        // Without an answer, nothing says that it is gone.
        return toApiError(e).code !== 'notFound';
      }
    };
    const unchanged = () => location === this.location && picked === this.picked && kept === this.#kept;
    if (picked && !(await exists(picked.target.path))) {
      let above = parentOf(picked.target.path);
      while (above && !(await exists(above))) above = parentOf(above);
      if (unchanged()) this.look(isWithin(above, this.path) ? above : this.path);
    } else if (kept !== null && !(await exists(kept))) {
      let above = parentOf(kept);
      while (above && !(await exists(above))) above = parentOf(above);
      if (unchanged()) this.#kept = isWithin(above, this.path) && above !== this.path ? above : null;
    }
  }
  /** A hidden item was asked for: it has no row, but stays the current item. */
  #reveal(path: string) {
    if (this.#index.has(path) || parentOf(path) !== this.path) return;
    const entry = this.entries.find((e) => e.addressable && e.name === nameOf(path));
    if (!entry) return;
    this.clear();
    this.picked = { target: { location: this.location, path }, name: entry.name, kind: entry.kind, size: weight(entry), addressable: true };
    app.inform(i18n.t.isHidden(shown(entry.name)));
  }
  /** Drops from the selection what is no longer in the table. */
  #prune() {
    const kept = [...this.selection].filter((id) => this.#index.has(id));
    if (kept.length !== this.selection.size) this.selection = new Set(kept);
    if (this.focused !== null && !this.#index.has(this.focused)) this.focused = null;
  }

  // --- Folders opened in place ---
  canOpen = (row: Row) => row.entry.kind === 'dir' && row.entry.addressable;
  isOpen = (row: Row) => this.tree && this.canOpen(row) && this.opened.has(row.path);
  /** Opened, and nothing of it is known yet. */
  isReading = (row: Row) => this.isOpen(row) && !this.#branches.get(row.path)?.entries && !this.#branches.get(row.path)?.error;
  entriesOf(path: string): Entry[] {
    return path === this.path ? this.entries : (this.#branches.get(path)?.entries ?? []);
  }

  async expand(path: string) {
    if (!this.opened.has(path)) this.opened = new Set(this.opened).add(path);
    await this.#read(path);
  }
  collapse(path: string) {
    this.opened = new Set([...this.opened].filter((p) => p !== path));
    this.#branches = new Map([...this.#branches].filter(([p]) => !isWithin(p, path)));
    this.#closed(path);
  }
  collapseAll() {
    const top = this.focused && this.path !== parentOf(this.focused) ? this.focused : null;
    this.opened = new Set();
    this.#branches = new Map();
    this.#closed(top && join(this.path, top.slice(this.path ? this.path.length + 1 : 0).split('/')[0]!));
  }
  /** Rows that disappear leave the selection; if it was only them, their folder takes it. */
  #closed(folder: string | null) {
    const { size } = this.selection;
    const at = this.focused;
    this.#prune();
    if (folder && size && !this.selection.size) this.selectOnly(folder);
    else if (folder && at !== null && this.focused === null) this.focused = this.#anchor = folder;
  }
  setTree(tree: boolean) {
    if (tree === this.tree) return;
    void app.change({ tree });
    if (tree) void this.#fill(this.entries, this.path);
    else this.#closed(this.focused && this.holderOf(this.focused));
  }

  #waiting: (() => void)[] = [];
  #running = 0;
  #turns = new Map<string, number>();
  /** Reads a folder opened in place, then the ones opened inside. */
  async #read(path: string) {
    const { location } = this;
    const root = this.path;
    const turn = (this.#turns.get(path) ?? 0) + 1;
    this.#turns.set(path, turn);
    const late = () => location !== this.location || root !== this.path || !this.opened.has(path) || this.#turns.get(path) !== turn;
    const slow = setTimeout(() => !late() && !this.#branches.has(path) && this.#set(path, { entries: null, error: null }), SLOW);
    // A tree with many open folders must not send all its questions at once.
    if (this.#running >= READINGS) await new Promise<void>((go) => this.#waiting.push(go));
    else this.#running++;
    let entries: Entry[] | null = null;
    try {
      if (!late()) entries = await api.list({ location, path });
      if (late() || !entries) return;
      this.#set(path, { entries, error: null });
      this.#forget(path, entries);
    } catch (e) {
      if (!late()) this.#set(path, { entries: null, error: toApiError(e) });
      return;
    } finally {
      clearTimeout(slow);
      const next = this.#waiting.shift();
      if (next) next();
      else this.#running--;
    }
    await this.#fill(entries, path);
  }
  async #fill(entries: Entry[], path: string) {
    if (!this.opened.size) return;
    const inside = entries.filter((e) => e.kind === 'dir' && e.addressable && this.opened.has(join(path, e.name)));
    await Promise.all(inside.map((e) => this.#read(join(path, e.name))));
  }
  #set(path: string, branch: Branch) {
    this.#branches = new Map(this.#branches).set(path, branch);
  }
  /** Folders that are gone would open again if one with the same name came back. */
  #forget(path: string, entries: Entry[]) {
    const inside = [...this.opened].filter((p) => p !== path && isWithin(p, path));
    if (!inside.length) return;
    const start = path ? path.length + 1 : 0;
    const dirs = new Set(entries.filter((e) => e.kind === 'dir').map((e) => e.name));
    const gone = new Set(inside.filter((p) => !dirs.has(p.slice(start).split('/')[0]!)));
    if (!gone.size) return;
    this.opened = new Set([...this.opened].filter((p) => !gone.has(p)));
    this.#branches = new Map([...this.#branches].filter(([p]) => !gone.has(p)));
  }
  /** A renamed item keeps its place, and a folder stays open, while the table is read again. */
  renamed(from: string, to: string) {
    const move = (p: string) => (p === from || p.startsWith(`${from}/`) ? to + p.slice(from.length) : p);
    const change = (all: Entry[]) => all.map((e) => (e.addressable && e.name === nameOf(from) ? { ...e, name: nameOf(to) } : e));
    const parent = parentOf(from);
    this.opened = new Set([...this.opened].map(move));
    if (this.#kept !== null) this.#kept = move(this.#kept);
    this.selection = new Set([...this.selection].map(move));
    if (this.focused !== null) this.focused = move(this.focused);
    if (this.#anchor !== null) this.#anchor = move(this.#anchor);
    if (this.picked) {
      const { target } = this.picked;
      this.picked = { ...this.picked, name: nameOf(move(target.path)), target: { ...target, path: move(target.path) } };
    }
    if (parent === this.path) this.entries = change(this.entries);
    this.#branches = new Map([...this.#branches].map(([p, b]) => [move(p), p === parent && b.entries ? { ...b, entries: change(b.entries) } : b]));
  }

  // --- Selection ---
  #select: string | null = null;
  /** Opens a folder with one of its items selected. */
  show(location: string, path: string) {
    const parent = parentOf(path);
    if (app.view.screen === 'explorer' && this.location === location && (this.path === parent || this.#index.has(path))) {
      this.selectOnly(path);
      return;
    }
    this.#select = path;
    app.go({ screen: 'explorer', location, path: parent });
  }
  clear() {
    this.selection = new Set();
    this.picked = null;
    this.focused = this.#anchor = this.#kept = null;
  }
  /** `kept`: the folder that the panels go on showing. */
  selectOnly(id: string, kept: string | null = null) {
    this.picked = null;
    this.#kept = kept;
    this.selection = new Set([id]);
    this.focused = this.#anchor = id;
  }
  toggle(id: string) {
    this.picked = this.#kept = null;
    const next = new Set(this.selection);
    if (!next.delete(id)) next.add(id);
    this.selection = next;
    this.focused = this.#anchor = id;
  }
  selectTo(id: string) {
    this.picked = this.#kept = null;
    const to = this.indexOf(id);
    const from = Math.max(0, this.indexOf(this.#anchor));
    this.selection = new Set(this.lines.slice(Math.min(from, to), Math.max(from, to) + 1).filter((l) => l.entry).map((l) => l.id));
    this.focused = id;
  }
  selectAll() {
    this.picked = this.#kept = null;
    this.selection = new Set(this.lines.filter((l) => l.entry).map((l) => l.id));
  }
  /** From a panel: an item of the table selects its row, any other is picked apart. */
  pick(item: Item, kept: string | null = null) {
    // A panel can still show another disk for a moment.
    if (item.target.location !== this.location) return;
    if (this.#index.has(item.target.path)) return this.selectOnly(item.target.path, kept);
    this.clear();
    this.picked = item;
    this.#kept = kept;
  }
  /** Shows a folder in the panels, with nothing selected. */
  look(path: string) {
    this.clear();
    if (path !== this.path) this.#kept = path;
  }
  /** Shows a folder in the panels. */
  view(path: string) {
    if (path === this.path) this.clear();
    else this.pick({ target: { location: this.location, path }, name: nameOf(path), kind: 'dir', size: null, addressable: true });
  }
}

function restOf(items: Entry[]): Rest | null {
  if (!items.length) return null;
  let size = 0;
  let known = 0;
  let files: number | null = 0;
  for (const e of items) {
    const w = weight(e);
    if (w !== null) {
      size += w;
      known++;
    }
    files = e.kind === 'dir' ? (e.files === null || files === null ? null : files + e.files) : files === null ? null : files + 1;
  }
  return { count: items.length, size: known ? size : null, exact: known === items.length, files, share: null };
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
app.afterJob.push(() => explorer.refresh());
