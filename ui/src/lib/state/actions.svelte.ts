import type { Target } from '../api';
import { api } from '../backend';
import { i18n } from '../i18n/index.svelte';
import { hasTrash, isWithin, parentOf, sameTarget, shown } from '../paths';
import { app, type Item } from './app.svelte';
import { explorer } from './explorer.svelte';

export const describe = (items: Item[]) =>
  items.length === 1 ? shown(items[0]!.name) : i18n.t.andOthers(shown(items[0]?.name ?? ''), items.length - 1);
export const placeName = (t: Target) => shown(t.path ? t.path.slice(t.path.lastIndexOf('/') + 1) : (app.location(t.location)?.label ?? ''));

export const here = (): Target => ({ location: explorer.location, path: explorer.path });

/** What the current selection allows. Read by the toolbar, the menu and the keyboard. */
class Allowed {
  #all = $derived(explorer.items.length > 0 && explorer.items.every((i) => i.addressable));
  #writable = $derived(!explorer.error && !!app.location(explorer.location) && !app.location(explorer.location)!.readOnly && !app.isOff(explorer.location));
  open = $derived(this.#all && explorer.items.length === 1);
  copy = $derived(this.#all && !app.isOff(explorer.location));
  cut = $derived(this.#all && this.#writable);
  remove = $derived(this.#all && this.#writable);
  rename = $derived(this.#all && this.#writable && explorer.items.length === 1 && !explorer.picked);
  compress = $derived(this.#all && this.#writable && explorer.items.length === 1 && explorer.items[0]!.kind === 'dir');
  create = $derived(this.#writable && !explorer.loading);
  paste = $derived(this.#writable && !!app.clipboard);
  readOnly = $derived(!!app.location(explorer.location)?.readOnly);
}
export const allowed = new Allowed();

export async function openItem(item: Item | undefined) {
  if (!item?.addressable) return;
  if (item.kind === 'dir') app.go({ screen: 'explorer', ...item.target });
  else await app.attempt(() => api.openFile(item.target), shown(item.name));
}

/** Opens a location; its server is connected first if needed. */
export function openLocation(id: string) {
  const go = () => app.go({ screen: 'explorer', location: id, path: '' });
  const server = app.serverOf(id);
  if (server && server.state === 'idle') void app.connect(server, go);
  else go();
}

export async function newFolder() {
  if (!allowed.create) return;
  const parent = here();
  const taken = new Set(explorer.entries.map((e) => e.name.toLowerCase()));
  const base = i18n.t.newFolder;
  let name = base;
  for (let i = 2; taken.has(name.toLowerCase()); i++) name = `${base} (${i})`;
  const done = await app.attempt(async () => {
    await api.createDir(parent, name);
    return true;
  });
  if (!done || !sameTarget(parent, here())) return;
  await explorer.reload();
  explorer.selectOnly(name);
  explorer.renaming = name;
}

export async function rename(oldName: string, newName: string) {
  explorer.renaming = null;
  if (!newName || newName === oldName) return;
  const parent = here();
  const target = { location: parent.location, path: parent.path ? `${parent.path}/${oldName}` : oldName };
  const done = await app.attempt(async () => {
    await api.rename(target, newName);
    return true;
  }, shown(newName));
  if (!done || !sameTarget(parent, here())) return;
  if (app.clipboard?.items.some((i) => i.target.location === target.location && isWithin(i.target.path, target.path))) app.clipboard = null;
  await explorer.reload();
  explorer.selectOnly(newName);
}

export function toClipboard(operation: 'copy' | 'move') {
  if (operation === 'copy' ? allowed.copy : allowed.cut) app.clipboard = { operation, items: explorer.items };
}
export function paste(destination: Target = here()) {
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
  const trash = hasTrash(app.location(explorer.location));
  app.open({ kind: 'delete', items: explorer.items, permanent: permanent || !trash });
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
