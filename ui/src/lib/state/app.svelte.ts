import type {
  ApiError, AsideBatch, Job, JobKind, Location, ScanInfo, Server, SetAsidePlan, SetAsideRequest, Settings, Skipped, Target, TransferCheck, UpdateInfo,
} from '../api';
import { api, toApiError } from '../backend';
import { i18n } from '../i18n/index.svelte';
import { shown } from '../paths';

/** Something the user can act on: a row of the table, a tile of the map, a large file. */
export interface Item {
  target: Target;
  name: string;
  kind: 'file' | 'dir' | 'symlink' | 'other';
  /** `null`: a folder that was not scanned. */
  size: number | null;
  addressable: boolean;
}

export type HelpSection = 'start' | 'cabinet' | 'duplicates' | 'safety' | 'keys' | 'about';
export type Dialog =
  | { kind: 'login'; server: Server; then?: () => void }
  | { kind: 'addServer' }
  | { kind: 'forget'; server: Server }
  | { kind: 'quit'; running: number }
  | { kind: 'settings' }
  | { kind: 'update'; update: UpdateInfo }
  | { kind: 'help'; section?: HelpSection }
  | { kind: 'delete'; items: Item[]; permanent: boolean }
  | { kind: 'transfer'; operation: 'copy' | 'move'; sources: Item[]; destination: Target; check: TransferCheck; done?: () => void }
  | { kind: 'compress'; item: Item }
  | { kind: 'source'; job: Job }
  /** `keep`: the folder that stays, for a pair. */
  | { kind: 'setAside'; request: SetAsideRequest; plan: SetAsidePlan; keep: string | null }
  | { kind: 'emptyAside'; batch: AsideBatch }
  | { kind: 'skipped'; items: Skipped[]; job?: JobKind };

export type View = { screen: 'storage' } | { screen: 'duplicates' } | { screen: 'explorer'; location: string; path: string };

export interface Notice { id: number; text: string; error: ApiError | null }
interface Rate { at: number; bytes: number; files: number; perSecond: number; filesPerSecond: number }

const RATE_WINDOW = 3;

class App {
  locals = $state.raw<Location[]>([]);
  servers = $state.raw<Server[]>([]);
  jobs = $state.raw<Job[]>([]);
  rates = $state.raw<Record<number, Rate>>({});
  scans = $state.raw<Record<string, ScanInfo | null>>({});
  settings = $state.raw<Settings>({ language: 'auto', theme: 'auto', showHidden: false, discovery: true, tree: false, updates: true });
  ready = $state(false);
  discovering = $state(false);

  #dialog = $state.raw<Dialog | null>(null);
  /** Finished archives, waiting for their question. */
  #questions = $state.raw<Dialog[]>([]);
  /** True while the user types a name or drags: a question must not cut that. */
  hold = $state(false);
  dialog = $derived<Dialog | null>(this.#dialog ?? (this.hold ? null : (this.#questions[0] ?? null)));
  questionsLeft = $derived(this.#questions.length - 1);
  /** An archive waits for an answer behind the open dialog. */
  questionWaits = $derived(this.#questions.length > 0);
  /** For an archive job, the job that deletes its source; 0 until its number is known. */
  sourceJobs = $state.raw<Record<number, number>>({});

  /** A newer version, until the user answers. */
  update = $state.raw<UpdateInfo | null>(null);
  notices = $state.raw<Notice[]>([]);
  clipboard = $state.raw<{ operation: 'copy' | 'move'; items: Item[] } | null>(null);
  busy = $state<string | null>(null);

  #history = $state.raw<View[]>([{ screen: 'storage' }]);
  #position = $state(0);
  view = $derived(this.#history[this.#position]!);
  canGoBack = $derived(this.#position > 0);
  canGoForward = $derived(this.#position < this.#history.length - 1);

  systemDark = $state(false);
  dark = $derived(this.settings.theme === 'auto' ? this.systemDark : this.settings.theme === 'dark');

  locations = $derived([...this.locals, ...this.servers.flatMap((s) => s.shares)]);
  running = $derived(this.jobs.filter((j) => j.state === 'running'));

  /** Called when a job that may have changed files or scans ends, with its last state. */
  afterJob: ((job: Job) => void)[] = [];
  /** Servers already tried without asking, so that a refusal is not repeated. */
  #tried = new Set<string>();
  #nextNotice = 1;

  async start() {
    const media = matchMedia('(prefers-color-scheme: dark)');
    this.systemDark = media.matches;
    media.addEventListener('change', () => (this.systemDark = media.matches));

    api.onJob((job) => this.#onJob(job));
    api.onServers((servers) => this.#onServers(servers));
    api.onClosing((running) => this.open({ kind: 'quit', running }));
    await Promise.all([
      this.attempt(async () => this.#apply(await api.settings())),
      this.attempt(async () => {
        this.locals = await api.localLocations();
        this.#readScans();
      }),
      this.attempt(async () => this.#onServers(await api.servers())),
      this.attempt(async () => (this.jobs = await api.jobs())),
    ]);
    this.ready = true;
    // The engine decides whether it is time to ask: at most once a day.
    void this.#checkUpdate();
    setInterval(() => void this.#checkUpdate(), 3_600_000);
    if (this.settings.discovery) void this.discover();
  }

  // --- New versions ---
  async #checkUpdate() {
    if (!this.settings.updates || this.update) return;
    try {
      this.update = await api.checkUpdate(false);
    } catch {
      // Nobody asked: without a connection, there is nothing to say.
    }
  }
  putOffUpdate() {
    const { update } = this;
    this.update = null;
    if (update) void this.attempt(() => api.putOffUpdate(update.version));
  }

  // --- Navigation ---
  go(view: View) {
    const now = this.view;
    if (view.screen !== 'explorer' ? view.screen === now.screen
      : now.screen === 'explorer' && view.location === now.location && view.path === now.path) return;
    this.notices = [];
    this.#history = [...this.#history.slice(0, this.#position + 1), view];
    this.#position++;
  }
  /** The current folder no longer exists: its place in the history goes to `view`. */
  replace(view: View) {
    this.#history = this.#history.with(this.#position, view);
  }
  back() {
    if (this.canGoBack) this.#position--;
  }
  forward() {
    if (this.canGoForward) this.#position++;
  }

  // --- Places ---
  location(id: string): Location | undefined {
    return this.locations.find((l) => l.id === id);
  }
  serverOf(id: string): Server | undefined {
    return this.servers.find((s) => s.shares.some((l) => l.id === id));
  }
  isOff(id: string): boolean {
    return this.serverOf(id)?.state === 'offline';
  }
  scanJob(location: string): Job | undefined {
    return this.running.find((j) => j.kind === 'scan' && j.location === location);
  }

  /** Connects without asking when possible, otherwise shows the sign-in dialog. */
  async connect(server: Server, then?: () => void) {
    if (server.access === 'required' && server.state !== 'offline') {
      this.open({ kind: 'login', server, then });
      return;
    }
    try {
      await api.connectServer(server.id, null);
      then?.();
    } catch (e) {
      const error = toApiError(e);
      if (['authRequired', 'badCredentials', 'accessDenied'].includes(error.code)) this.open({ kind: 'login', server, then });
      else this.fail(error, server.name);
    }
  }
  async discover() {
    if (this.discovering) return;
    this.discovering = true;
    await this.attempt(() => api.discover());
    this.discovering = false;
  }
  async refreshSpaces() {
    await this.attempt(async () => {
      this.locals = await api.localLocations();
      this.#onServers(await api.servers());
    });
  }

  #onServers(servers: Server[]) {
    this.servers = servers;
    this.#readScans();
    for (const s of servers) {
      if (s.state !== 'idle' || s.access === 'required' || s.error || this.#tried.has(s.id)) continue;
      this.#tried.add(s.id);
      // The outcome, refusal included, arrives in the state of the server.
      api.connectServer(s.id, null).then(
        () => {},
        () => {},
      );
    }
  }
  #readScans() {
    for (const l of this.locations) if (!(l.id in this.scans)) void this.readScan(l.id);
  }
  async readScan(id: string) {
    this.scans = { ...this.scans, [id]: this.scans[id] ?? null };
    try {
      const info = await api.scanInfo(id);
      this.scans = { ...this.scans, [id]: info };
    } catch {
      // No information is the same as no scan.
    }
  }

  // --- Jobs ---
  #onJob(job: Job) {
    const before = this.jobs.find((j) => j.id === job.id);
    this.jobs = before ? this.jobs.map((j) => (j.id === job.id ? job : j)) : [...this.jobs, job];
    if (job.state === 'running') {
      this.#rate(job, before?.phase !== job.phase);
      return;
    }
    if (before && before.state !== 'running') return;
    if (job.kind === 'archive' && job.state === 'done' && job.archive) this.#questions = [...this.#questions, { kind: 'source', job }];
    if (job.kind === 'open') {
      if (job.error && job.error.code !== 'cancelled') this.fail(job.error, job.title);
      else if (job.state === 'done') this.inform(i18n.t.openedCopy(shown(job.title)), true);
      return;
    }
    if (job.kind === 'scan') void this.readScan(job.location);
    // A search scans first the places that never were.
    else if (job.kind === 'duplicates') for (const l of this.locations) { if (!this.scans[l.id]) void this.readScan(l.id); }
    else void this.refreshSpaces();
    for (const f of this.afterJob) f(job);
  }
  #rate(job: Job, restart: boolean) {
    const at = performance.now() / 1000;
    const { bytesDone: bytes, filesDone: files } = job.progress;
    const last = this.rates[job.id];
    if (!last || restart || bytes < last.bytes) {
      this.rates = { ...this.rates, [job.id]: { at, bytes, files, perSecond: 0, filesPerSecond: 0 } };
      return;
    }
    const elapsed = at - last.at;
    if (elapsed < 0.4) return;
    const weight = last.perSecond || last.filesPerSecond ? Math.min(1, elapsed / RATE_WINDOW) : 1;
    const mix = (old: number, now: number) => old + (now - old) * weight;
    this.rates = {
      ...this.rates,
      [job.id]: {
        at, bytes, files,
        perSecond: mix(last.perSecond, (bytes - last.bytes) / elapsed),
        filesPerSecond: mix(last.filesPerSecond, (files - last.files) / elapsed),
      },
    };
  }
  /** Whether deleting the source can still be offered for a finished archive. */
  sourceOffered(archive: Job): boolean {
    if (!archive.archive?.canDeleteSource) return false;
    const id = this.sourceJobs[archive.id];
    if (id === undefined) return true;
    const state = this.jobs.find((j) => j.id === id)?.state;
    return state === 'failed' || state === 'cancelled';
  }
  async deleteSource({ id, title }: Job) {
    this.sourceJobs = { ...this.sourceJobs, [id]: 0 };
    const job = await this.attempt(() => api.deleteArchiveSource(id), title);
    const { [id]: _, ...others } = this.sourceJobs;
    this.sourceJobs = job === undefined ? others : { ...others, [id]: job };
  }
  async dismissJob(id: number) {
    await this.attempt(async () => {
      await api.dismissJob(id);
      const state = this.jobs.find((j) => j.id === id)?.state;
      this.jobs = this.jobs.filter((j) => j.id !== id);
      // Without its failed deletion, an archive can offer it again.
      if (state === 'failed' || state === 'cancelled')
        this.sourceJobs = Object.fromEntries(Object.entries(this.sourceJobs).filter(([, job]) => job !== id));
    });
  }
  async startScan(location: string) {
    await this.attempt(() => api.startScan(location), this.location(location)?.label);
  }

  // --- Dialogs and messages ---
  // The properties of a dialog are gone once it is closed: read them before.
  open(dialog: Dialog) {
    this.#dialog = dialog;
  }
  close() {
    if (this.#dialog) this.#dialog = null;
    else this.#questions = this.#questions.slice(1);
  }
  fail(e: unknown, about?: string) {
    const error = toApiError(e);
    if (error.code === 'cancelled') return;
    const text = (about ? about + i18n.t.colon : '') + i18n.t.errors[error.code];
    this.#notify({ id: this.#nextNotice++, text, error });
  }
  /** `stays`: until it is closed or another folder is opened. */
  inform(text: string, stays = false) {
    const id = this.#nextNotice++;
    this.#notify({ id, text, error: null });
    if (!stays) setTimeout(() => this.dropNotice(id), 9000);
  }
  #notify(notice: Notice) {
    this.notices = [...this.notices.filter((n) => n.text !== notice.text), notice].slice(-3);
  }
  dropNotice(id: number) {
    this.notices = this.notices.filter((n) => n.id !== id);
  }
  /** Runs an action; its error becomes a message. */
  async attempt<T>(action: () => Promise<T>, about?: string): Promise<T | undefined> {
    try {
      return await action();
    } catch (e) {
      this.fail(e, about);
      return undefined;
    }
  }

  // --- Settings ---
  #apply(settings: Settings) {
    this.settings = settings;
    i18n.choice = settings.language;
  }
  async change(change: Partial<Settings>) {
    this.#apply({ ...this.settings, ...change });
    if (change.discovery) void this.discover();
    await this.attempt(() => api.saveSettings(this.settings));
  }
}

export const app = new App();
