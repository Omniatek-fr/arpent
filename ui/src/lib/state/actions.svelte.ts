import type { Target } from '../api';
import { api } from '../backend';
import { i18n } from '../i18n/index.svelte';
import { isWithin, join, nameOf, parentOf, shown } from '../paths';
import { app, type Item } from './app.svelte';
import { explorer, type Row } from './explorer.svelte';

export const describe = (items: Item[]) =>
  items.length === 1 ? shown(items[0]!.name) : i18n.t.andOthers(shown(items[0]?.name ?? ''), items.length - 1);
export const placeName = (t: Target) => shown(t.path ? nameOf(t.path) : (app.location(t.location)?.label ?? ''));

export const here = (): Target => ({ location: explorer.location, path: explorer.path });

/** What the current selection allows. Read by the toolbar, the menu and the keyboard. */
class Allowed {
  #all = $derived(explorer.items.length > 0 && explorer.items.every((i) => i.addressable));
  #writable = $derived(!explorer.error && !!app.location(explorer.location) && !app.location(explorer.location)!.readOnly && !app.isOff(explorer.location));
  /** One folder and something inside it are two items for the user, although an operation takes one. */
  #one = $derived(this.#all && explorer.chosen.length === 1);
  open = $derived(this.#one);
  copy = $derived(this.#all && !app.isOff(explorer.location));
  cut = $derived(this.#all && this.#writable);
  remove = $derived(this.#all && this.#writable);
  rename = $derived(this.#one && this.#writable && !explorer.picked);
  compress = $derived(this.#one && this.#writable && explorer.items[0]!.kind === 'dir');
  create = $derived(this.#writable && !explorer.loading);
  paste = $derived(this.#writable && !!app.clipboard);
  /** Where a new folder goes: the open folder, or the one selected in the tree. */
  into = $derived.by<Target>(() => {
    const [item] = explorer.items;
    return explorer.tree && !explorer.picked && this.#one && item!.kind === 'dir' ? item!.target : here();
  });
  /** The same for a paste; a folder just copied is not its own destination. */
  pasteInto = $derived.by<Target>(() => {
    const { location, path } = this.into;
    return app.clipboard?.items.some((i) => i.target.location === location && isWithin(path, i.target.path)) ? here() : this.into;
  });
  readOnly = $derived(!!app.location(explorer.location)?.readOnly);
}
export const allowed = new Allowed();

export async function openItem(item: Item | undefined) {
  if (!item?.addressable) return;
  if (item.kind === 'dir') app.go({ screen: 'explorer', ...item.target });
  else await app.attempt(() => api.openFile(item.target), shown(item.name));
}

/** From the folder that a panel shows to the one above; above the open folder, the table follows. */
export function goAbove({ location, path }: Target) {
  if (!path) return;
  if (path === explorer.path) app.go({ screen: 'explorer', location, path: parentOf(path) });
  else explorer.view(parentOf(path));
}

/** Opens a location; its server is connected first if needed. */
export function openLocation(id: string) {
  const go = () => app.go({ screen: 'explorer', location: id, path: '' });
  const server = app.serverOf(id);
  if (server && server.state === 'idle') void app.connect(server, go);
  else go();
}

/** The user is still in the folder where an action started. */
const staying = ({ location, path }: Target) => explorer.location === location && explorer.path === path;

export async function newFolder() {
  if (!allowed.create) return;
  const open = here();
  const parent = allowed.into;
  const inside = parent.path !== open.path;
  if (inside) await explorer.expand(parent.path);
  if (!staying(open)) return;
  const taken = new Set(explorer.entriesOf(parent.path).map((e) => e.name.toLowerCase()));
  const base = i18n.t.newFolder;
  let name = base;
  for (let i = 2; taken.has(name.toLowerCase()); i++) name = `${base} (${i})`;
  const done = await app.attempt(async () => {
    await api.createDir(parent, name);
    return true;
  });
  if (!done || !staying(open)) return;
  await explorer.reload();
  if (!staying(open)) return;
  const path = join(parent.path, name);
  explorer.selectOnly(path, parent.path);
  explorer.renaming = path;
}

export async function rename(row: Row, newName: string) {
  explorer.renaming = null;
  if (!newName || newName === row.entry.name) return;
  const open = here();
  const target = { location: open.location, path: row.path };
  const done = await app.attempt(async () => {
    await api.rename(target, newName);
    return true;
  }, shown(newName));
  if (!done || !staying(open)) return;
  if (app.clipboard?.items.some((i) => i.target.location === target.location && isWithin(i.target.path, target.path))) app.clipboard = null;
  const path = join(parentOf(row.path), newName);
  // Another row may have been chosen meanwhile: that click is what ended the typing.
  explorer.renamed(row.path, path);
  await explorer.reload();
}
/** Starts typing a new name in the row of the selected item. */
export function startRename() {
  if (allowed.rename) explorer.renaming = explorer.chosen[0]!.target.path;
}

export function toClipboard(operation: 'copy' | 'move') {
  if (operation === 'copy' ? allowed.copy : allowed.cut) app.clipboard = { operation, items: explorer.items };
}
export function paste(destination: Target = allowed.pasteInto) {
  const clip = app.clipboard;
  if (!clip || !allowed.paste) return;
  void transfer(clip.operation, clip.items, destination, () => {
    if (clip.operation === 'move' && app.clipboard === clip) app.clipboard = null;
  });
}

/** Checks the destination, asks if something needs a decision, then starts. */
export async function transfer(operation: 'copy' | 'move', items: Item[], destination: Target, done?: () => void) {
  const sources = items.map((i) => i.target);
  const inPlace = sources.every((s) => s.location === destination.location && parentOf(s.path) === destination.path);
  if (inPlace && operation === 'move') return done?.();
  if (inPlace) {
    // A copy beside the original: replacing or skipping would make no sense.
    await app.attempt(() => api.startTransfer('copy', sources, destination, 'keepBoth'));
    return done?.();
  }
  const slow = setTimeout(() => (app.busy = i18n.t.checking), 300);
  const check = await app.attempt(() => api.checkTransfer(operation, sources, destination), describe(items));
  clearTimeout(slow);
  app.busy = null;
  if (!check) return;
  if (check.conflicts.length || !check.fits) {
    app.open({ kind: 'transfer', operation, sources: items, destination, check, done });
    return;
  }
  await app.attempt(async () => {
    // Nothing is in the way; if a file appears meanwhile, both are kept.
    await api.startTransfer(operation, sources, destination, 'keepBoth');
    done?.();
  });
}

export function askDelete(permanent = false) {
  if (!allowed.remove) return;
  app.open({ kind: 'delete', items: explorer.items, permanent: permanent || !app.location(explorer.location)?.trash });
}
export function askCompress() {
  const item = explorer.items[0];
  if (allowed.compress && item) app.open({ kind: 'compress', item });
}

/** What a drop of `items` on `destination` does; `null` when it is not possible. */
export function dropEffect(items: Item[], destination: Target): 'copy' | 'move' | null {
  const place = app.location(destination.location);
  const server = app.serverOf(destination.location);
  if (!place || place.readOnly || (server && server.state !== 'connected')) return null;
  for (const { target } of items) {
    if (target.location !== destination.location) continue;
    if (isWithin(destination.path, target.path) || parentOf(target.path) === destination.path) return null;
  }
  if (items.every((i) => i.target.location === destination.location)) return 'move';
  return 'copy';
}
