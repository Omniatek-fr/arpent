import type { AsideBatch, Copy, DuplicateGroup, DuplicatePair, DuplicateParams, DuplicateResults, Job, Location, MatchedFile, ScanInfo, SetAsideRequest, Side, Target } from '../api';
import { api, toApiError } from '../backend';
import { i18n } from '../i18n/index.svelte';
import { isWithin, nameOf, shown } from '../paths';
import { openLocation, placeName } from './actions.svelte';
import { app } from './app.svelte';
import type { MenuEntry } from './menu.svelte';

export const PAGE = 100;
/** The engine cuts every answer there. */
const LIMIT = 1000;
/** Smallest sizes offered in the form. */
export const SIZES = [1e6, 10e6, 100e6, 1e9];
/** A search scans again the places whose scan is older. */
const SCAN_AGE = 86_400_000;
export const ASIDE_FOLDER = 'Arpent-duplicates';
/** Results are read again at most this often while a search goes on. */
const REST = 400;

export const keyOf = ({ location, path }: Target) => `${location}\0${path}`;
export const pairKey = (p: DuplicatePair) => `${keyOf(p.a)}\0${keyOf(p.b)}`;
/** Inside the folder of what was set aside, which is never searched. */
export const isAside = ({ path }: Target) => isWithin(path, ASIDE_FOLDER);
export const oneFolder = (p: DuplicatePair) => keyOf(p.a) === keyOf(p.b);

/** Several servers can have a share with the same name. */
export function locationName(id: string): string {
  const label = app.location(id)?.label ?? id;
  const server = app.serverOf(id);
  return shown(server ? `${server.name} / ${label}` : label);
}
/** Where an item is: its location, then the folders that hold it. */
export const whereIs = ({ location, path }: Side): string => [locationName(location), ...path.split('/').slice(0, -1).map(shown)].join(' / ');
export const fullPath = (t: Side): string => [locationName(t.location), ...t.path.split('/').filter(Boolean).map(shown)].join(' / ');

/** Whether a location can be read now. */
export function usable(l: Location | undefined): boolean {
  if (!l) return false;
  const server = app.serverOf(l.id);
  return !server || (server.state === 'connected' && !(server.access === 'guest' && !l.space));
}

/** The search scans this location first, although it was already scanned. */
export const isOld = (scan: ScanInfo) => i18n.now - scan.finishedAt >= SCAN_AGE;

/** Reads `count` items, or fewer if there are no more, in as many answers as needed. */
async function pages<T>(count: number, read: (from: number, count: number) => Promise<T[]>): Promise<T[]> {
  const out: T[] = [];
  while (out.length < count) {
    const next = await read(out.length, Math.min(LIMIT, count - out.length));
    if (!next.length) break;
    out.push(...next);
  }
  return out;
}

/** Each side is still the same folder, or one above or below it, and the other is not. */
function sameSides(before: DuplicatePair, now: DuplicatePair): boolean {
  if (pairKey(before) === pairKey(now)) return true;
  const near = (x: Side, y: Side) => x.location === y.location && (isWithin(x.path, y.path) || isWithin(y.path, x.path));
  return near(before.a, now.a) && near(before.b, now.b) && !(near(before.a, now.b) && near(before.b, now.a));
}

interface Opened {
  /** As it was when `files` were read. */
  pair: DuplicatePair; search: number; files: MatchedFile[]; loading: boolean;
}
interface OpenBatch { id: string; files: { path: string; size: number }[]; loading: boolean }

/** The search for duplicates: what the form asks, the results, what is checked, what was set aside. */
class Duplicates {
  // --- Form ---
  /** Places chosen in the form: whole locations, and folders sent from a menu. */
  chosen = $state.raw<ReadonlySet<string>>(new Set());
  folders = $state.raw<Target[]>([]);
  minSize = $state(1e6);
  across = $state(false);
  /** The form is open although there are results. */
  asking = $state(false);
  starting = $state(false);

  places = $derived.by<Target[]>(() => {
    const all = [...app.locations.map((l) => ({ location: l.id, path: '' })), ...this.folders]
      .filter((p) => this.chosen.has(keyOf(p)) && usable(app.location(p.location)));
    // A folder inside another chosen place would be searched twice.
    return all.filter((p) => !all.some((o) => o !== p && o.location === p.location && isWithin(p.path, o.path)));
  });
  severalDisks = $derived(new Set(this.places.map((p) => app.location(p.location)?.spaceGroup ?? p.location)).size > 1);
  params = $derived<DuplicateParams>({ places: this.places, minSize: this.minSize, across: this.across && this.severalDisks });

  // --- Results ---
  /** The first answer came: before that, "no search" is not known. */
  ready = $state(false);
  results = $state.raw<DuplicateResults | null>(null);
  /** All that was found was set aside. */
  cleared = $state(false);
  /** Files were put back since: the results do not show them. */
  restored = $state(false);
  #more = $state.raw<DuplicateGroup[]>([]);
  groups = $derived([...(this.results?.top ?? []), ...this.#more]);
  loadingGroups = $state(false);
  view = $state<'folders' | 'files'>('folders');
  opened = $state.raw<Opened | null>(null);
  /** Folder to keep in the open pair. */
  keep = $state<'a' | 'b' | null>(null);
  /** Copies to set aside, by place: numbers change when the results do. */
  #checked = $state.raw<ReadonlySet<string>>(new Set());
  planning = $state(false);
  /** Scroll position, kept while another screen is open. */
  scroll = 0;

  /** The last search that ended: its error and its unreadable files stay when its line is dismissed. */
  #ended = $state.raw<Job | null>(null);
  job = $derived([...app.jobs, this.#ended].find((j) => j?.kind === 'duplicates' && j.id === this.results?.job) ?? null);
  searching = $derived(this.results?.state === 'running' || app.running.some((j) => j.kind === 'duplicates'));
  #acting = $derived(app.running.some((j) => ['setAside', 'restoreAside', 'emptyAside'].includes(j.kind)));
  /** Why nothing can be set aside, put back or emptied for now. */
  blocked = $derived(this.searching ? i18n.t.dup.pauseFirst : this.#acting ? i18n.t.dup.waitFirst : null);

  // --- Set aside ---
  batches = $state.raw<AsideBatch[]>([]);
  openBatch = $state.raw<OpenBatch | null>(null);
  /** Batches whose folder was not found. */
  missing = $state.raw<ReadonlySet<string>>(new Set());
  #operations = new Map<number, string>();
  /** The screen has to show what was set aside. */
  seeking = $state(false);

  #shown = false;
  #stale = true;

  start() {
    app.afterJob.push((job) => this.#afterJob(job));
    api.onDuplicates(() => this.#changed());
  }
  /** The screen opens. */
  enter() {
    this.#shown = true;
    if (this.#stale) void this.read();
    void this.readBatches();
  }
  leave() {
    this.#shown = false;
  }
  #changed() {
    if (this.#shown) void this.read();
    else this.#stale = true;
  }
  #afterJob(job: Job) {
    if (job.kind === 'duplicates') {
      this.#ended = job;
      return this.#changed();
    }
    if (job.kind !== 'setAside' && job.kind !== 'restoreAside' && job.kind !== 'emptyAside') return;
    const batch = this.#operations.get(job.id);
    if (batch && job.error?.code === 'notFound') this.#miss(batch, true);
    // Even an operation that stopped may have put files back.
    if (job.kind === 'restoreAside' && job.error?.code !== 'notFound' && job.report?.files !== 0) this.restored = true;
    this.#operations.delete(job.id);
    this.#changed();
    void this.readBatches();
  }

  // --- Reading ---
  #wanted = false;
  #loop: Promise<void> | null = null;
  /** Reads the results again. One reading at a time; it ends after one that began later than the call. */
  read(): Promise<void> {
    this.#wanted = true;
    return (this.#loop ??= this.#readAll().finally(() => (this.#loop = null)));
  }
  async #readAll() {
    while (this.#wanted) {
      this.#wanted = this.#stale = false;
      await app.attempt(() => this.#readOnce());
      if (this.#wanted) await new Promise((r) => setTimeout(r, REST));
    }
  }
  async #readOnce() {
    const results = await api.duplicates();
    const before = this.opened;
    let more: DuplicateGroup[] = [];
    let opened = before;
    if (results) {
      // What the user had unfolded stays unfolded.
      const { search, top } = results;
      const count = this.#more.length && Math.min(this.#more.length, results.groups - top.length);
      const groups = await this.#orNothing(pages(count, (from, n) => api.duplicateGroups(search, top.length + from, n)));
      const known = new Set(top.map((g) => g.id));
      more = groups.filter((g) => !known.has(g.id) && known.add(g.id));
      const pair = before && this.#samePair(before, results);
      if (!pair) opened = null;
      else if (search !== before.search || pair.rows !== before.pair.rows || pairKey(pair) !== pairKey(before.pair)) {
        const wanted = Math.min(pair.rows, Math.max(PAGE, before.files.length));
        const files = await this.#orNothing(pages(wanted, (from, n) => api.pairFiles(search, pair.id, from, n)));
        opened = { pair, search, files, loading: false };
      }
    }
    this.cleared = !!results && !results.groups && (this.cleared || (this.results?.job === results.job && !!this.results.groups));
    this.results = results;
    this.#more = more;
    if (this.opened === before) {
      if (before && opened && !sameSides(before.pair, opened.pair)) this.keep = null;
      this.opened = opened;
    } else this.#wanted = true;
    this.ready = true;
  }
  /** A pair keeps its number during a search, while its folders may still change. */
  #samePair({ pair, search }: Opened, results: DuplicateResults): DuplicatePair | undefined {
    if (search === results.search) return results.pairs.find((p) => p.id === pair.id);
    const swapped = pairKey({ ...pair, a: pair.b, b: pair.a });
    return results.pairs.find((p) => pairKey(p) === pairKey(pair) || pairKey(p) === swapped);
  }
  /** The results changed between two questions: another reading is on its way. */
  async #orNothing<T>(answer: Promise<T[]>): Promise<T[]> {
    try {
      return await answer;
    } catch (e) {
      if (toApiError(e).code === 'notFound') return [];
      throw e;
    }
  }
  /** Runs an action on the results; if they changed, they are read again. */
  async #onResults<T>(action: () => Promise<T>): Promise<T | undefined> {
    try {
      return await action();
    } catch (e) {
      if (toApiError(e).code !== 'notFound') app.fail(e, i18n.t.dup.title);
      else {
        await this.read();
        app.inform(i18n.t.dup.changed);
      }
      return undefined;
    }
  }

  // --- Search ---
  /** Opens the screen with these places already chosen. */
  find(places: Target[]) {
    this.folders = places.filter((p) => p.path);
    this.chosen = new Set(places.map(keyOf));
    this.across = false;
    this.asking = true;
    this.scroll = 0;
    app.go({ screen: 'duplicates' });
  }
  choose(place: Target, on: boolean) {
    const next = new Set(this.chosen);
    if (on) next.add(keyOf(place));
    else next.delete(keyOf(place));
    this.chosen = next;
  }
  async search(params: DuplicateParams) {
    if (this.starting) return;
    this.starting = true;
    const again = params === this.results?.params;
    const job = await app.attempt(() => api.startDuplicates(params), i18n.t.dup.title);
    if (job !== undefined) {
      this.cleared = this.restored = false;
      if (!again) {
        this.#checked = new Set();
        this.opened = null;
        this.#more = [];
        this.scroll = 0;
      }
      await this.read();
      this.asking = false;
    }
    this.starting = false;
  }
  pause() {
    const job = app.running.find((j) => j.kind === 'duplicates');
    if (job) void app.attempt(() => api.cancelJob(job.id));
  }

  // --- By folders ---
  isOpen(pair: DuplicatePair): boolean {
    return this.opened?.pair.id === pair.id && this.opened.search === this.results?.search;
  }
  async open(pair: DuplicatePair) {
    this.keep = null;
    if (this.isOpen(pair)) {
      this.opened = null;
      return;
    }
    this.opened = { pair, search: this.results!.search, files: [], loading: true };
    await this.#nextFiles();
  }
  async moreFiles() {
    if (!this.opened || this.opened.loading) return;
    this.opened = { ...this.opened, loading: true };
    await this.#nextFiles();
  }
  async #nextFiles() {
    const before = this.opened!;
    const next = await this.#onResults(() => api.pairFiles(before.search, before.pair.id, before.files.length, PAGE));
    if (this.opened === before) this.opened = { ...before, files: [...before.files, ...(next ?? [])], loading: false };
    // The results were read meanwhile, and left this page aside.
    else if (this.opened?.pair.id === before.pair.id && this.opened.loading) this.opened = { ...this.opened, loading: false };
  }

  // --- By files ---
  async moreGroups() {
    const { results } = this;
    if (!results || this.loadingGroups) return;
    this.loadingGroups = true;
    const next = await this.#onResults(() => api.duplicateGroups(results.search, this.groups.length, PAGE));
    if (next && this.results?.search === results.search) {
      const known = new Set(this.groups.map((g) => g.id));
      this.#more = [...this.#more, ...next.filter((g) => !known.has(g.id))];
    }
    this.loadingGroups = false;
  }
  /** Positions of the checked copies. Never all of them: one always stays, here or among those
   *  that are not listed. */
  checkedIn(group: DuplicateGroup): number[] {
    if (!this.#checked.size) return [];
    const at = group.copies.flatMap((c, i) => (this.#checked.has(keyOf(c)) ? [i] : []));
    return at.length < group.count ? at : [];
  }
  check(group: DuplicateGroup, copy: Copy, on: boolean) {
    // From what is seen as checked, so that nothing hidden comes back.
    const next = new Set(this.#checked);
    const seen = new Set(this.checkedIn(group).map((i) => keyOf(group.copies[i]!)));
    if (on && !seen.has(keyOf(copy)) && seen.size >= group.count - 1) return;
    for (const c of group.copies) if (!seen.has(keyOf(c))) next.delete(keyOf(c));
    if (on) next.add(keyOf(copy));
    else next.delete(keyOf(copy));
    this.#checked = next;
  }
  uncheck() {
    this.#checked = new Set();
  }
  marked = $derived.by(() => {
    const out = { files: 0, bytes: 0, groups: [] as { id: number; remove: number[] }[] };
    for (const g of this.groups) {
      const remove = this.checkedIn(g);
      if (!remove.length) continue;
      out.files += remove.length;
      out.bytes += remove.length * g.size;
      out.groups.push({ id: g.id, remove });
    }
    return out;
  });

  // --- Setting aside ---
  /** Counts what the request would do, then asks. `keep`: the folder that stays. */
  async ask(request: SetAsideRequest, keep: string | null = null) {
    if (this.planning || this.blocked) return;
    this.planning = true;
    const slow = setTimeout(() => (app.busy = i18n.t.dup.planning), 300);
    const plan = await this.#onResults(() => api.planSetAside(request));
    clearTimeout(slow);
    app.busy = null;
    this.planning = false;
    if (plan && app.view.screen === 'duplicates') app.open({ kind: 'setAside', request, plan, keep });
  }
  async setAside(request: SetAsideRequest) {
    const job = await this.#onResults(() => api.setAside(request));
    if (job !== undefined && 'groups' in request) this.uncheck();
  }

  async readBatches() {
    const batches = await app.attempt(() => api.asideBatches());
    if (!batches) return;
    this.batches = batches;
    const open = this.openBatch;
    if (!open) return;
    const batch = batches.find((b) => b.id === open.id);
    if (!batch) this.openBatch = null;
    else {
      const wanted = Math.min(batch.files, Math.max(PAGE, open.files.length));
      const files = await app.attempt(() => pages(wanted, (from, n) => api.asideFiles(open.id, from, n)));
      if (files && this.openBatch === open) this.openBatch = { ...open, files, loading: false };
    }
  }
  /** Opens the screen on what was set aside. */
  showAside() {
    this.seeking = true;
    app.go({ screen: 'duplicates' });
  }
  async showBatch(id: string) {
    if (this.openBatch?.id === id) {
      this.openBatch = null;
      return;
    }
    this.openBatch = { id, files: [], loading: false };
    await this.moreAside();
  }
  async moreAside() {
    if (!this.openBatch || this.openBatch.loading) return;
    const before = (this.openBatch = { ...this.openBatch, loading: true });
    const next = await app.attempt(() => api.asideFiles(before.id, before.files.length, PAGE));
    if (this.openBatch === before) this.openBatch = { ...before, files: [...before.files, ...(next ?? [])], loading: false };
  }
  #miss(id: string, yes: boolean) {
    const next = new Set(this.missing);
    if (yes) next.add(id);
    else next.delete(id);
    this.missing = next;
  }
  async #onBatch(id: string, action: () => Promise<number>) {
    this.#miss(id, false);
    try {
      const job = await action();
      this.#operations.set(job, id);
      // It may have failed before its number was known.
      if (app.jobs.find((j) => j.id === job)?.error?.code === 'notFound') this.#miss(id, true);
    } catch (e) {
      if (toApiError(e).code === 'notFound') this.#miss(id, true);
      else app.fail(e, i18n.t.dup.aside);
    }
  }
  restore = (batch: AsideBatch) => this.#onBatch(batch.id, () => api.restoreAside(batch.id));
  empty = (batch: AsideBatch) => this.#onBatch(batch.id, () => api.emptyAside(batch.id));
  async forget(batch: AsideBatch) {
    await app.attempt(() => api.forgetAside(batch.id));
    this.#miss(batch.id, false);
    await this.readBatches();
  }
}

export const duplicates = new Duplicates();
/** Name of a side for a title: its folder, or its whole location. */
export const sideName = (s: Side) => (s.path ? shown(nameOf(s.path)) : placeName(s));

/** Menu of a location, in the sidebar and in the list of storage. */
export function locationMenu(l: Location): MenuEntry[] {
  const { t } = i18n;
  return [
    { label: t.open, icon: 'folder', run: () => openLocation(l.id) },
    null,
    { label: app.scans[l.id] ? t.rescan : t.scan, icon: 'scan', disabled: !usable(l) || !!app.scanJob(l.id), run: () => app.startScan(l.id) },
    { label: t.dup.here, icon: 'duplicates', disabled: !usable(l), run: () => duplicates.find([{ location: l.id, path: '' }]) },
  ];
}
