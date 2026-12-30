// Invented data and simulated jobs, to work on the interface in a browser.
// Addresses belong to the range reserved for documentation (RFC 5737).
// ?keyring=off: no system keyring. ?deletion=stop: the first deletion of a source stops
// half-way. ?slow: the content of a folder takes a while to come. ?links=stop: no link opens.
// ?update=direct, password, page or offline: a new version, and how it can be installed.
// ?duplicates=stop: the first search fails half-way. ?duplicates=unplugged: the files set
// aside are out of reach. ?duplicates=many: a file with too many copies to be shown by folders,
// and files seen by two paths.
import type {
  Api, ApiError, ArchiveReport, AsideBatch, Category, CategoryStat, Conflict, Copy, DuplicateGroup, DuplicatePair, DuplicateParams,
  Entry, EntryKind, ErrorCode, FileHit, Job, JobKind, Location, OpReport, Part, ScanInfo, Server, SetAsideRequest, Settings, Shelf,
  Skipped, Space, Target,
} from './api';
import { isWithin, join, nameOf, parentOf } from './paths';

const options = new URLSearchParams(location.search);
const GB = 1e9;
const TB = 1e12;
const MB = 1e6;
const DAY = 86_400_000;
const NOW = Date.now();

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const fail = (code: ErrorCode, detail: string, path: string | null = null): ApiError => ({ code, detail, path });
const copyOf = <T>(value: T): T => structuredClone(value);

let seed = 7;
const random = () => {
  seed = (seed * 1_103_515_245 + 12_345) & 0x7fffffff;
  return seed / 0x7fffffff;
};
const between = (a: number, b: number) => a + random() * (b - a);

// --- Files -------------------------------------------------------------------------

interface Node {
  name: string; kind: EntryKind; size: number; modified: number;
  children: Map<string, Node> | null;
  total: number; files: number;
  hidden?: boolean; unreadable?: boolean; addressable?: boolean;
  /** Files with the same number have the same content. */
  content?: number;
}

const file = (name: string, size: number, daysAgo = between(3, 1500)): Node => ({
  name, kind: 'file', size: Math.round(size), modified: NOW - daysAgo * DAY, children: null, total: Math.round(size), files: 1,
  hidden: name.startsWith('.'),
});
const dir = (name: string, children: Node[], daysAgo = between(3, 900)): Node => {
  const node: Node = {
    name, kind: 'dir', size: 0, modified: NOW - daysAgo * DAY, total: 0, files: 0,
    children: new Map(children.map((c) => [c.name, c])), hidden: name.startsWith('.'),
  };
  measure(node);
  return node;
};
const measure = (node: Node) => {
  node.total = 0;
  node.files = 0;
  for (const c of node.children?.values() ?? []) {
    node.total += c.total;
    node.files += c.files;
  }
};
const series = (count: number, name: (i: number) => string, min: number, max: number) =>
  Array.from({ length: count }, (_, i) => file(name(i), between(min, max)));
const two = (n: number) => String(n).padStart(2, '0');

const photos = () =>
  dir('Photos', [
    ...[2017, 2018, 2019, 2020, 2021, 2022, 2023, 2024, 2025].map((year) =>
      dir(String(year), ['01 Winter', '02 Garden', '03 Coast', '04 Mountains', '05 Family'].map((album) =>
        dir(`${year}-${album}`, [
          ...series(Math.round(between(20, 70)), (i) => `IMG_${4000 + i}.jpg`, 3 * MB, 9 * MB),
          ...series(Math.round(between(4, 26)), (i) => `IMG_${4000 + i}.raw`, 22 * MB, 34 * MB),
          ...series(Math.round(between(0, 5)), (i) => `MOV_${4100 + i}.mp4`, 40 * MB, 320 * MB),
        ]))),
    ),
    file('contact-sheet.pdf', 48 * MB),
    file('.thumbnails.db', 210 * MB),
  ]);

const photosToPrint = () => {
  const { children } = find('local:/mnt/data', 'Photos/2019/2019-03 Coast');
  return dir('Photos to print', [...children!.values()].slice(0, 24).map((n) => cloneNode(n)), 60);
};

function buildSystem(): Node {
  const root = dir('', [
    dir('Applications', ['Editor', 'Browser', 'Office', 'Maps', 'Player', 'Drawing'].map((n) =>
      dir(n, [
        file(`${n.toLowerCase()}.exe`, between(40, 260) * MB),
        ...series(12, (i) => `module-${two(i + 1)}.dll`, 2 * MB, 60 * MB),
        dir('resources', series(30, (i) => `pack-${two(i + 1)}.bin`, 1 * MB, 30 * MB)),
      ]))),
    dir('Users', [
      dir('camille', [
        dir('Desktop', [photosToPrint(), file('notes.txt', 4200), file('budget 2025.xlsx', 86_000), file('floor plan.pdf', 3.4 * MB)]),
        dir('Documents', [
          dir('Invoices', series(64, (i) => `invoice-${2021 + (i % 5)}-${two((i % 12) + 1)}-${two(i)}.pdf`, 60_000, 900_000)),
          ...series(28, (i) => `report ${two(i + 1)}.docx`, 40_000, 5 * MB),
        ]),
        dir('Downloads', [
          file('linux-desktop-24.04.iso', 6.1 * GB, 40), file('linux-server-22.04.iso', 2.2 * GB, 400),
          file('backup-phone.zip', 18.4 * GB, 120), file('concert.mkv', 9.7 * GB, 260),
          ...series(40, (i) => `download (${i + 1}).pdf`, 200_000, 20 * MB),
        ]),
        dir('Virtual machines', [file('test-windows.vhdx', 64.2 * GB, 30), file('test-linux.qcow2', 21.8 * GB, 12)]),
        dir('.cache', series(120, (i) => `${(i * 7919).toString(16)}.tmp`, 100_000, 90 * MB)),
      ]),
    ]),
    dir('System', series(180, (i) => `component-${two(i + 1)}.dll`, 1 * MB, 180 * MB)),
    file('swapfile.sys', 16 * GB, 1),
  ]);
  const add = (path: string, ...nodes: Node[]) => addTo(root, path, nodes);
  const get = (path: string) => under(root, path);
  add('Users/camille/Downloads', cloneNode(get('Users/camille/Downloads/linux-desktop-24.04.iso'), 'linux-desktop-24.04 (1).iso'),
    cloneNode(get('Users/camille/Downloads/concert.mkv'), 'concert (1).mkv'));
  add('Applications', cloneNode(get('Applications/Office'), 'Office (previous)'));
  return root;
}
/** Adds items to a tree under construction. */
function addTo(root: Node, path: string, nodes: Node[]) {
  for (const n of nodes) under(root, path).children!.set(n.name, n);
  for (let p = path; ; p = parentOf(p)) {
    measure(under(root, p));
    if (!p) return;
  }
}

// Two names that are not valid Unicode may look the same.
const unreadableNames = () => ['1', '2'].map((n): [string, Node] =>
  [`\0${n}`, { ...file('unreadable-\ufffd-name.dat', Number(n) * 12 * MB), addressable: false }]);

function buildData(): Node {
  const readings = dir('readings', Array.from({ length: 100_000 }, (_, i) =>
    file(`reading-${String(i + 1).padStart(6, '0')}.csv`, 1800 + ((i * 97) % 4000), 1 + (i % 700))));
  const root = dir('', [
    photos(),
    dir('Projects', [
      dir('weather-station', [
        readings,
        dir('src', series(46, (i) => `module_${two(i + 1)}.py`, 1500, 60_000)),
        file('README.md', 5200), file('model.stl', 84 * MB),
      ]),
      dir('house plans', [
        ...series(22, (i) => `sheet-${two(i + 1)}.dwg`, 4 * MB, 90 * MB),
        ...series(22, (i) => `sheet-${two(i + 1)}.pdf`, 1 * MB, 12 * MB),
        dir('scans', series(80, (i) => `scan-${two(i + 1)}.tif`, 60 * MB, 220 * MB)),
      ]),
      dir('old website', [
        ...series(140, (i) => `page-${two(i + 1)}.html`, 4000, 90_000),
        dir('images', series(90, (i) => `picture-${two(i + 1)}.png`, 200_000, 6 * MB)),
        file('database.sql', 1.9 * GB),
      ]),
    ]),
    dir('Survey archives', [
      ...series(34, (i) => `field-notes-${two(i + 1)}.csv`, 60 * MB, 480 * MB),
      ...series(18, (i) => `point-cloud-${two(i + 1)}.xyz`, 0.6 * GB, 3.1 * GB),
      { ...file('locked.xyz', 740 * MB), unreadable: true },
    ]),
    dir('Music', ['Ambient', 'Choir', 'Jazz', 'Piano'].map((g) =>
      dir(g, series(60, (i) => `${two(i + 1)} ${g}.flac`, 18 * MB, 46 * MB)))),
    dir('Disk images', [file('laptop-2023.img', 96 * GB, 700), file('router.img', 512 * MB), file('rescue.iso', 1.1 * GB)]),
    dir('Empty folder', []),
    file('r\u00e9sum\u00e9.txt', 3100),
    { ...file('latest', 0), kind: 'symlink' },
  ]);
  for (const [key, node] of unreadableNames()) root.children!.set(key, node);
  // The pictures of a former computer, most of which were sorted since.
  addTo(root, 'Disk images', [dir('laptop-2023 pictures', [
    ...['2019', '2020'].map((year) => cloneNode(under(root, `Photos/${year}`))),
    dir('Unsorted', Array.from({ length: 45 }, (_, i) => file(`DSC_${1200 + i}.jpg`, (5 + (i % 7)) * MB, 1200 + i)), 900),
  ], 700)]);
  if (options.get('duplicates') === 'many') {
    const video = file('presentation.mp4', 50 * MB, 200);
    addTo(root, 'Projects', [dir('Clients', Array.from({ length: 13 }, (_, i) => dir(`Client ${two(i + 1)}`, [cloneNode(video)], 200)), 200)]);
  }
  const coast = 'Photos/2022/2022-03 Coast';
  addTo(root, coast, ['IMG_4000', 'IMG_4001', 'IMG_4002'].flatMap((n) => [2, 3].map((i) => cloneNode(under(root, `${coast}/${n}.raw`), `${n} (${i}).raw`))));
  return root;
}

function buildMedia(): Node {
  return dir('', [
    dir('Films', Array.from({ length: 96 }, (_, i) =>
      dir(`Film ${two(i + 1)} (${1960 + ((i * 7) % 65)})`, [
        file(`film-${two(i + 1)}.mkv`, between(7, 62) * GB), file(`film-${two(i + 1)}.srt`, 90_000), file('poster.jpg', 1.2 * MB),
      ]))),
    dir('Series', ['Harbour', 'Night Train', 'The Atlas', 'Lighthouse', 'Northern Road'].map((show) =>
      dir(show, [1, 2, 3, 4].map((season) =>
        dir(`Season ${season}`, series(10, (i) => `${show} S0${season}E${two(i + 1)}.mkv`, 1.6 * GB, 6.4 * GB)))))),
    dir('Concerts', series(24, (i) => `concert-${two(i + 1)}.m2ts`, 18 * GB, 44 * GB)),
    dir('Recordings', series(140, (i) => `recording-${two(i + 1)}.ts`, 1.2 * GB, 9 * GB)),
    dir('Audiobooks', series(70, (i) => `book-${two(i + 1)}.m4b`, 180 * MB, 900 * MB)),
    dir('Holiday videos', series(36, (i) => `clip-${two(i + 1)}.mp4`, 0.4 * GB, 5 * GB)),
  ]);
}

function buildBackups(): Node {
  const films = [...find('smb:192.0.2.10/Media', 'Films').children!.values()].slice(10, 22);
  return dir('', [
    dir('Films to sort', films.map((n) => cloneNode(n)), 300),
    dir('Desktop', series(18, (i) => `desktop-full-${two(i + 1)}.vbk`, 60 * GB, 140 * GB)),
    dir('Laptop', series(26, (i) => `laptop-${two(i + 1)}.zip`, 12 * GB, 40 * GB)),
    dir('Phones', series(12, (i) => `phone-${two(i + 1)}.tar.gz`, 4 * GB, 22 * GB)),
    file('old-server.img', 1.2 * TB, 1600),
  ]);
}

const buildFamily = () =>
  dir('', [cloneNode(find('local:/mnt/data', 'Photos')), dir('Documents', series(210, (i) => `document-${two(i + 1)}.pdf`, 90_000, 14 * MB))]);
const buildPrivate = () => dir('', [dir('Letters', series(32, (i) => `letter-${two(i + 1)}.odt`, 20_000, 400_000))]);
const buildWork = () =>
  dir('', [
    dir('Studio', series(48, (i) => `session-${two(i + 1)}.wav`, 0.3 * GB, 2.4 * GB)),
    dir('Exports', series(60, (i) => `export-${two(i + 1)}.mov`, 1 * GB, 12 * GB)),
  ]);
const buildAttic = () =>
  dir('', [
    dir('2012-2016', series(60, (i) => `bundle-${two(i + 1)}.tar`, 8 * GB, 40 * GB)),
    dir('Documents', series(300, (i) => `scan-${two(i + 1)}.pdf`, 1 * MB, 40 * MB)),
  ]);

// --- Locations ---------------------------------------------------------------------

const place = (id: string, label: string, address: string, extra: Partial<Location>): Location => ({
  id, label, address, kind: 'smb', fsType: null, space: null, spaceGroup: null, readOnly: false, trash: false, ...extra,
});
const locals: Location[] = [
  place('local:/', 'System', '/', { kind: 'fixed', fsType: 'ext4', space: { total: 256 * GB, free: 82 * GB }, spaceGroup: 'disk-a', trash: true }),
  place('local:/mnt/data', 'Data', '/mnt/data', { kind: 'fixed', fsType: 'ext4', space: { total: 1 * TB, free: 752 * GB }, spaceGroup: 'disk-b', trash: true }),
];
const share = (host: string, name: string, extra: Partial<Location>) =>
  place(`smb:${host}/${name}`, name, `\\\\${host}\\${name}`, extra);
const atlasSpace: Space = { total: 10 * TB, free: 0.44 * TB };
const borealShares = [
  share('192.0.2.24', 'Family', { space: { total: 1 * TB, free: 896 * GB }, spaceGroup: 'boreal-1' }),
  share('192.0.2.24', 'Work', { space: { total: 1 * TB, free: 484 * GB }, spaceGroup: 'boreal-2', readOnly: true }),
];
let servers: Server[] = [
  {
    id: 'atlas', name: 'atlas', address: '192.0.2.10', manual: false, state: 'connected', access: 'guest', username: null, seenAt: null, error: null,
    shares: [
      share('192.0.2.10', 'Media', { space: atlasSpace, spaceGroup: 'atlas-1' }),
      share('192.0.2.10', 'Backups', { space: atlasSpace, spaceGroup: 'atlas-1' }),
      share('192.0.2.10', 'Private', {}),
    ],
  },
  { id: 'boreal', name: 'boreal', address: '192.0.2.24', manual: false, state: 'idle', access: 'required', username: null, seenAt: null, error: null, shares: [] },
  {
    id: 'cumulus', name: 'cumulus', address: '192.0.2.31', manual: true, state: 'offline', access: 'saved', username: 'camille', seenAt: '192.0.2.77',
    error: fail('unreachable', 'connect to 192.0.2.31:445 timed out after 5 s'),
    shares: [share('192.0.2.31', 'Attic', { space: { total: 4 * TB, free: 2.52 * TB }, spaceGroup: 'cumulus-1' })],
  },
];

const builders: Record<string, () => Node> = {
  'local:/': buildSystem, 'local:/mnt/data': buildData,
  'smb:192.0.2.10/Media': buildMedia, 'smb:192.0.2.10/Backups': buildBackups, 'smb:192.0.2.10/Private': buildPrivate,
  'smb:192.0.2.24/Family': buildFamily, 'smb:192.0.2.24/Work': buildWork, 'smb:192.0.2.31/Attic': buildAttic,
};
const trees = new Map<string, Node>();
const tree = (id: string): Node => {
  let t = trees.get(id);
  if (!t) {
    const build = builders[id];
    if (!build) throw fail('notFound', `unknown location ${id}`);
    trees.set(id, (t = build()));
  }
  return t;
};

const scannedAt = new Map<string, number>([
  ['local:/mnt/data', NOW - 2 * DAY], ['smb:192.0.2.10/Media', NOW - 9 * DAY], ['smb:192.0.2.31/Attic', NOW - 34 * DAY],
]);

const locationOf = (id: string) => [...locals, ...servers.flatMap((s) => s.shares)].find((l) => l.id === id);
const need = (id: string): Location => {
  const l = locationOf(id);
  if (!l) throw fail('notFound', `unknown location ${id}`);
  const server = servers.find((s) => s.shares.includes(l));
  if (server?.state === 'offline') throw server.error ?? fail('unreachable', 'timed out');
  if (server?.access === 'guest' && !l.space) throw fail('accessDenied', 'STATUS_ACCESS_DENIED (0xC0000022)');
  return l;
};
const find = (location: string, path: string): Node => under(tree(location), path);
const under = (root: Node, path: string): Node => {
  let node = root;
  for (const name of path.split('/').filter(Boolean)) {
    const next = node.children?.get(name);
    if (!next) throw fail('notFound', 'No such file or directory (os error 2)', path);
    node = next;
  }
  return node;
};
/** Recomputes the totals from a folder up to the root. */
const settle = (location: string, path: string) => {
  for (let p = path; ; p = parentOf(p)) {
    measure(find(location, p));
    if (!p) return;
  }
};
const spend = (id: string, bytes: number) => {
  const group = locationOf(id)?.spaceGroup;
  const change = (l: Location) =>
    l.spaceGroup === group && l.space ? { ...l, space: { ...l.space, free: Math.max(0, l.space.free - bytes) } } : l;
  locals.splice(0, locals.length, ...locals.map(change));
  servers = servers.map((s) => ({ ...s, shares: s.shares.map(change) }));
};
const writable = (id: string) => {
  if (need(id).readOnly) throw fail('readOnly', 'the share is mounted read-only');
};
const checkName = (name: string) => {
  if (!name || /[<>:"/\\|?*]/.test(name) || /[ .]$/.test(name)) throw fail('invalidName', `"${name}" is not allowed here`);
};
const freeName = (siblings: Map<string, Node>, name: string) => {
  const dot = name.lastIndexOf('.');
  const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ''];
  let candidate = name;
  for (let i = 2; siblings.has(candidate); i++) candidate = `${stem} (${i})${ext}`;
  return candidate;
};
let nextContent = 1;
const cloneNode = (n: Node, name = n.name): Node => {
  if (n.kind === 'file') n.content ??= nextContent++;
  return { ...n, name, children: n.children && new Map([...n.children].map(([k, c]) => [k, cloneNode(c)])) };
};

// --- Scan results ------------------------------------------------------------------

const TYPES: [Category, RegExp][] = [
  ['video', /\.(mkv|mp4|mov|ts|m2ts|avi)$/i], ['image', /\.(jpe?g|png|raw|tiff?|psd)$/i], ['audio', /\.(flac|mp3|wav|m4b)$/i],
  ['document', /\.(pdf|docx|xlsx|txt|md|csv|srt|dwg)$/i], ['archive', /\.(zip|7z|gz|tar|rar)$/i],
  ['diskImage', /\.(iso|img|vhdx|qcow2|vbk)$/i], ['code', /\.(py|html|sql|js|rs)$/i], ['program', /\.(exe|dll|msi|sys)$/i],
];
const categoryOf = (name: string): Category => TYPES.find(([, r]) => r.test(name))?.[0] ?? 'other';

const walk = function* (node: Node, path: string): Generator<[Node, string]> {
  for (const c of node.children?.values() ?? []) {
    const p = join(path, c.name);
    yield [c, p];
    if (c.children) yield* walk(c, p);
  }
};

const scanned = (id: string) => {
  if (!scannedAt.has(id)) throw fail('notFound', 'no scan for this location');
};

// --- Jobs --------------------------------------------------------------------------

const jobs = new Map<number, Job>();
const onJob = new Set<(job: Job) => void>();
const onServers = new Set<(servers: Server[]) => void>();
const emitJob = (job: Job) => onJob.forEach((f) => f(copyOf(job)));
const emitServers = () => onServers.forEach((f) => f(copyOf(servers)));
let nextJob = 1;

interface Work {
  bytes: number; files: number; seconds: number; names?: string[];
  /** The total is unknown until the end. */
  open?: boolean;
  /** The second half reads everything back; the total of bytes counts both. */
  verify?: boolean;
  /** Name of what the job waits for; its time starts when there is nothing any more. */
  hold?: () => string | null;
  /** Changes the progress, or stops the job with an error. */
  step?: (job: Job, whole: number) => void;
  finish: (job: Job) => void;
}
function run(kind: JobKind, title: string, location: string, work: Work): number {
  const id = nextJob++;
  const job: Job = {
    id, kind, title, location, state: 'running', phase: 'working', startedAt: Date.now(), finishedAt: null,
    error: null, report: null, archive: null,
    progress: { bytesDone: 0, bytesTotal: work.open ? 0 : work.bytes * (work.verify ? 2 : 1), filesDone: 0, filesTotal: work.open ? 0 : work.files, current: '' },
  };
  jobs.set(id, job);
  const names = work.names ?? [];
  let start = performance.now();
  const timer = setInterval(() => {
    if (job.state !== 'running') return clearInterval(timer);
    const whole = Math.min(1, (performance.now() - start) / (work.seconds * 1000));
    const part = work.verify ? Math.min(1, whole * 2) : whole;
    if (work.verify && whole >= 0.5) job.phase = 'verifying';
    job.progress.bytesDone = Math.round(work.bytes * (work.verify ? 2 : 1) * whole);
    job.progress.filesDone = Math.round(work.files * part);
    job.progress.current = names[Math.min(names.length - 1, Math.floor(part * names.length))] ?? '';
    try {
      const awaited = work.hold?.() ?? null;
      if (awaited !== null) {
        start = performance.now();
        job.progress = { bytesDone: 0, bytesTotal: 0, filesDone: 0, filesTotal: 0, current: awaited };
        return emitJob(job);
      }
      work.step?.(job, whole);
      if (whole >= 1) {
        job.state = 'done';
        work.finish(job);
      }
    } catch (e) {
      job.state = 'failed';
      job.error = e as ApiError;
    }
    if (job.state !== 'running') {
      clearInterval(timer);
      job.finishedAt = Date.now();
    }
    emitJob(job);
    if (job.kind === 'duplicates' && job.state !== 'running') emitDuplicates();
  }, 100);
  emitJob(job);
  return id;
}
const titleOf = (targets: Target[]) => nameOf(targets[0]?.path ?? '') + (targets.length > 1 ? ` (+${targets.length - 1})` : '');
const sum = (targets: Target[]) =>
  targets.reduce((a, t) => {
    const n = find(t.location, t.path);
    return { bytes: a.bytes + n.total, files: a.files + n.files };
  }, { bytes: 0, files: 0 });
const secondsFor = (bytes: number) => Math.min(9, 1.4 + bytes / (40 * GB));
const remove = (t: Target) => {
  const node = find(t.location, t.path);
  find(t.location, parentOf(t.path)).children?.delete(nameOf(t.path));
  settle(t.location, parentOf(t.path));
  return node;
};
const unreadableIn = (node: Node, path: string): Skipped[] =>
  [...walk(node, path)].filter(([n]) => n.unreadable)
    .map(([, p]) => ({ path: p, reason: fail('accessDenied', 'Permission denied (os error 13)', p) }));

// --- Duplicates --------------------------------------------------------------------

const ASIDE = 'Arpent-duplicates';
/** Files with more copies give no pair. */
const MAX_COPIES = 8;
/** Items in one answer, and copies in one answer for groups. */
const LIMIT = 1000;
const COPIES_LIMIT = 2000;
const cut = <T>(all: T[], from: number, count: number) => all.slice(from, from + Math.min(count, LIMIT));
interface Group extends DuplicateGroup { key: string }
interface Search {
  params: DuplicateParams; id: number; job: Job; found: Group[];
  /** Number of each pair: it stays the same while the search goes on. */
  pairs: Map<string, number>;
}
interface Aside { batch: AsideBatch; items: { path: string; size: number; keep: Copy }[] }
let search: Search | null = null;
let searches = 0;
/** What was already read: a search that starts again does not read it twice. */
const compared = new Set<string>();
let asides: Aside[] = [];
let stopSearch = options.get('duplicates') === 'stop';
const onDuplicates = new Set<() => void>();
const emitDuplicates = () => onDuplicates.forEach((f) => f());

const diskOf = (id: string) => locationOf(id)?.spaceGroup ?? id;
const gain = (g: DuplicateGroup) => g.size * (g.copies.length - 1);
function groupsIn({ places, minSize, across }: DuplicateParams): Group[] {
  const by = new Map<string, Group>();
  const seen = new Set<string>();
  // Building a disk can make copies of the files of another one.
  for (const p of places) tree(p.location);
  for (const { location, path: from } of places) {
    for (const [n, path] of walk(find(location, from), from)) {
      const at = `${location}\0${path}`;
      if (n.content === undefined || n.size < minSize || isWithin(path, ASIDE) || seen.has(at)) continue;
      seen.add(at);
      const key = across ? String(n.content) : `${n.content}\0${diskOf(location)}`;
      const group = by.get(key) ?? { id: by.size + 1, key, size: n.size, count: 0, copies: [] };
      group.copies.push({ location, path, modified: n.modified });
      by.set(key, group);
    }
  }
  return [...by.values()].filter((g) => g.copies.length > 1)
    .map((g) => ({ ...g, copies: g.copies.sort((a, b) => a.path.length - b.path.length) }))
    .sort((a, b) => gain(b) - gain(a));
}

interface FoundPair extends DuplicatePair { matches: [Group, number, number][] }
/** The highest folders below which the paths are the same. */
function pairsOf({ found, pairs: ids, params }: Search): FoundPair[] {
  const by = new Map<string, FoundPair>();
  for (const g of found) {
    if (g.copies.length > MAX_COPIES) continue;
    g.copies.forEach((a, i) => g.copies.slice(i + 1).forEach((b, k) => {
      let [x, y] = [parentOf(a.path), parentOf(b.path)];
      const same = a.location === b.location && x === y;
      if (same && i) return;
      if (nameOf(a.path) === nameOf(b.path)) while (x && y && nameOf(x) === nameOf(y)) [x, y] = [parentOf(x), parentOf(y)];
      const [one, two] = [{ location: a.location, path: x }, { location: b.location, path: y }];
      const swap = `${two.location}\0${two.path}` < `${one.location}\0${one.path}`;
      const [first, second] = swap ? [two, one] : [one, two];
      const key = [first.location, first.path, second.location, second.path].join('\0');
      if (!ids.has(key)) ids.set(key, ids.size + 1);
      const pair = by.get(key) ?? {
        id: ids.get(key)!, a: first, b: second, files: 0, bytes: 0, filesInA: null, filesInB: null, allInA: null, allInB: null, rows: 0, matches: [],
        program: [first, second].some((s) => /^(Applications|System)(\/|$)/.test(s.path)),
        acrossDisks: diskOf(first.location) !== diskOf(second.location),
      };
      // Side by side, each copy goes; in two folders, a file counts once whatever its copies.
      if (same || pair.matches.at(-1)?.[0] !== g) {
        pair.files++;
        pair.bytes += g.size;
      }
      pair.rows++;
      pair.matches.push(swap ? [g, i + 1 + k, i] : [g, i, i + 1 + k]);
      by.set(key, pair);
    }));
  }
  const count = ({ location, path }: Target, least: number) =>
    [...walk(find(location, path), path)].filter(([n]) => n.kind === 'file' && n.size >= least).length;
  const sorted = [...by.values()].sort((a, b) => b.bytes - a.bytes);
  for (const p of sorted) {
    [p.filesInA, p.filesInB] = [count(p.a, params.minSize), count(p.b, params.minSize)];
    [p.allInA, p.allInB] = [count(p.a, 0), count(p.b, 0)];
  }
  return sorted;
}
const current = (id: number): Search => {
  if (!search || search.id !== id) throw fail('notFound', `search ${id} is no longer the current one`);
  return search;
};
const pairIn = (s: Search, id: number): FoundPair => {
  const pair = pairsOf(s).find((p) => p.id === id);
  if (!pair) throw fail('notFound', `no pair ${id}`);
  return pair;
};
const plain = ({ id, size, copies }: Group): DuplicateGroup => ({ id, size, count: copies.length, copies: copies.slice(0, 100) });
/** A page can be shorter than asked when the groups have many copies. */
const groupPage = (found: Group[], from: number, count: number) => {
  let copies = 0;
  const page = cut(found, from, count).map(plain);
  const end = page.findIndex((g) => (copies += g.copies.length) > COPIES_LIMIT);
  return page.slice(0, end < 0 ? undefined : Math.max(1, end));
};
/** The copies that go, each with one that stays. */
function movesOf(request: SetAsideRequest) {
  const s = current(request.search);
  const going = new Map<Group, Set<number>>();
  const add = (g: Group, i: number) => going.set(g, (going.get(g) ?? new Set()).add(i));
  let pairs: DuplicatePair[];
  if ('pair' in request) {
    const pair = pairIn(s, request.pair);
    for (const [g, a, b] of pair.matches) add(g, request.side === 'a' ? a : b);
    pairs = [pair];
  } else {
    for (const { id, remove } of request.groups) for (const i of remove) add(s.found.find((g) => g.id === id)!, i);
    pairs = pairsOf(s).filter((p) => p.matches.some(([g, a, b]) => going.get(g)?.has(a) || going.get(g)?.has(b)));
  }
  let kept = 0;
  const moves = [...going].flatMap(([g, indexes]) => {
    if (indexes.size === g.copies.length) kept += Number(indexes.delete(0));
    const keep = g.copies.find((_, i) => !indexes.has(i))!;
    return [...indexes].map((i) => ({ group: g, copy: g.copies[i]!, keep, size: g.size }));
  });
  return { moves, kept, program: pairs.some((p) => p.program), acrossDisks: pairs.some((p) => p.acrossDisks) };
}
const refuseBusy = () => {
  const job = [...jobs.values()].find((j) => j.state === 'running' && ['duplicates', 'setAside', 'restoreAside', 'emptyAside'].includes(j.kind));
  if (job) throw fail('busy', `job ${job.id} is running`);
};
const put = (location: string, path: string, node: Node) => {
  let at = tree(location);
  for (const name of parentOf(path).split('/').filter(Boolean)) {
    if (!at.children!.has(name)) at.children!.set(name, dir(name, [], 0));
    at = at.children!.get(name)!;
  }
  at.children!.set(nameOf(path), node);
  settle(location, parentOf(path));
};
const exists = ({ location, path }: Target) => {
  try {
    return !!find(location, path);
  } catch {
    return false;
  }
};
const asideOf = (id: string, reach = true): Aside => {
  const aside = asides.find((a) => a.batch.id === id);
  if (!aside) throw fail('notFound', `no batch ${id}`);
  const { location, folder } = aside.batch;
  if (reach && (options.get('duplicates') === 'unplugged' || !exists({ location, path: folder }))) throw fail('notFound', 'No such file or directory (os error 2)', folder);
  return aside;
};
/** Ends an operation on files set aside: those that `take` refuses stay in the batch. */
function runAside(kind: 'restoreAside' | 'emptyAside', id: string, take: (item: Aside['items'][number], location: string, from: string) => void): number {
  refuseBusy();
  const aside = asideOf(id);
  const { location, folder, files, bytes } = aside.batch;
  return run(kind, nameOf(folder), location, {
    files, bytes, seconds: 1.2, names: aside.items.map((i) => i.path),
    finish: (job) => {
      const report: OpReport = { files: 0, bytes: 0, skipped: [], unmeasured: false };
      const left = aside.items.filter((item) => {
        try {
          take(item, location, join(folder, item.path));
          report.files++;
          report.bytes += item.size;
          return false;
        } catch (e) {
          report.skipped.push({ path: item.path, reason: e as ApiError });
          return true;
        }
      });
      if (left.length) {
        aside.items = left;
        Object.assign(aside.batch, { files: left.length, bytes: left.reduce((a, i) => a + i.size, 0) });
      } else {
        asides = asides.filter((a) => a !== aside);
        remove({ location, path: folder });
        if (!find(location, ASIDE).children!.size) remove({ location, path: ASIDE });
      }
      job.report = report;
    },
  });
}

let interrupt = options.get('deletion') === 'stop';
let stopUpdate = false;
const onUpdate = new Set<(d: { done: number; total: number | null }) => void>();
let settings: Settings = { language: 'auto', theme: 'auto', showHidden: false, discovery: true, tree: false, updates: true };
try {
  settings = { ...settings, ...JSON.parse(localStorage.getItem('arpent-demo') ?? '{}') };
} catch { /* unusable storage: defaults */ }

export const demoApi: Api = {
  async localLocations() {
    return copyOf(locals);
  },
  async servers() {
    return copyOf(servers);
  },
  async discover() {
    await wait(700);
    emitServers();
  },
  async addServer(address) {
    if (!/^[\w.:-]+$/.test(address)) throw fail('invalidName', `"${address}" is not an address`);
    await wait(400);
    const known = servers.find((s) => s.address === address || s.name === address);
    if (known) return copyOf(known);
    const added: Server = {
      id: address, name: address, address, manual: true, state: 'connecting', access: 'unknown', username: null, seenAt: null, shares: [], error: null,
    };
    servers = [...servers, added];
    emitServers();
    setTimeout(() => {
      servers = servers.map((s) => s.id === address
        ? { ...s, state: 'offline', error: fail('unreachable', `connect to ${address}:445 timed out after 5 s`) } : s);
      emitServers();
    }, 1500);
    return copyOf(added);
  },
  async connectServer(id, credentials) {
    await wait(500);
    const server = servers.find((s) => s.id === id);
    if (!server) throw fail('notFound', `unknown server ${id}`);
    if (server.state === 'connected' && !credentials) return copyOf(server);
    const moved = server.state === 'offline' && server.seenAt;
    if (moved && !credentials) throw fail('authRequired', `${server.name} is now at ${moved}`);
    if (server.state === 'offline' && (!moved || credentials?.address !== moved)) throw server.error ?? fail('unreachable', 'timed out');
    if (!credentials) throw fail('authRequired', 'STATUS_ACCESS_DENIED for the guest account');
    if (credentials.username !== 'demo' || credentials.password !== 'demo') throw fail('badCredentials', 'STATUS_LOGON_FAILURE (0xC000006D)');
    const lost = credentials.remember && options.get('keyring') === 'off';
    const next: Server = {
      ...server, address: moved || server.address, seenAt: null, state: 'connected', access: credentials.remember && !lost ? 'saved' : 'session', username: credentials.username,
      shares: id === 'boreal' ? copyOf(borealShares)
        : server.shares.map((s) => (s.space ? s : { ...s, space: atlasSpace, spaceGroup: 'atlas-1' })),
      error: lost ? fail('keyringUnavailable', 'org.freedesktop.secrets was not provided by any .service files') : null,
    };
    servers = servers.map((s) => (s.id === id ? next : s));
    emitServers();
    return copyOf(next);
  },
  async forgetServer(id) {
    servers = servers.filter((s) => s.id !== id);
    emitServers();
  },

  async list({ location, path }) {
    await wait(location.startsWith('smb:') ? 180 : 30);
    need(location);
    const node = find(location, path);
    if (!node.children) throw fail('notFound', 'Not a directory (os error 20)', path);
    const known = scannedAt.has(location);
    return [...node.children.values()].map((n): Entry => ({
      name: n.name, kind: n.kind, size: n.size, onDisk: n.size, modified: n.modified, hidden: !!n.hidden,
      addressable: n.addressable !== false,
      total: known && n.children ? n.total : null, files: known && n.children ? n.files : null,
    }));
  },
  async createDir(parent, name) {
    writable(parent.location);
    checkName(name);
    const node = find(parent.location, parent.path);
    if (node.children?.has(name)) throw fail('alreadyExists', 'File exists (os error 17)', name);
    node.children?.set(name, dir(name, [], 0));
  },
  async rename(target, newName) {
    writable(target.location);
    checkName(newName);
    const siblings = find(target.location, parentOf(target.path)).children!;
    const node = find(target.location, target.path);
    if (siblings.has(newName)) throw fail('alreadyExists', 'File exists (os error 17)', newName);
    siblings.delete(node.name);
    siblings.set(newName, Object.assign(node, { name: newName }));
  },
  async openFile(target) {
    const node = find(target.location, target.path);
    if (node.kind !== 'file') throw fail('unsupported', 'not a regular file', target.path);
    if (target.location.startsWith('smb:'))
      run('open', node.name, target.location, { ...sum([target]), seconds: 2, finish: () => {} });
  },
  async revealInSystem() {},

  async startScan(id) {
    const location = need(id);
    const running = [...jobs.values()].find((j) => j.state === 'running' && j.kind === 'scan' && j.location === id);
    if (running) return running.id;
    const root = tree(id);
    const names = [...walk(root, '')].filter(([n]) => n.children).map(([, p]) => p);
    return run('scan', location.label, id, {
      bytes: root.total, files: root.files, seconds: 3.5, open: true, names,
      finish: (job) => {
        scannedAt.set(id, Date.now());
        job.report = { files: root.files, bytes: root.total, skipped: [], unmeasured: false };
      },
    });
  },
  async scanInfo(id): Promise<ScanInfo | null> {
    const at = scannedAt.get(id);
    if (!at) return null;
    const root = tree(id);
    let dirs = 0;
    for (const [n] of walk(root, '')) if (n.children) dirs++;
    return { location: id, finishedAt: at, files: root.files, dirs, bytes: root.total, unreadable: id === 'smb:192.0.2.10/Media' ? 3 : 0 };
  },
  async contents({ location, path }) {
    scanned(location);
    if (options.has('slow')) await wait(900);
    const top = find(location, path);
    if (!top.children) throw fail('notFound', 'not a folder', path);
    const part = (n: Node, at: string): Part => {
      const by = new Map<Category, number>();
      for (const [f] of walk(n, at)) if (f.kind === 'file') by.set(categoryOf(f.name), (by.get(categoryOf(f.name)) ?? 0) + f.size);
      const category = n.kind === 'file' ? categoryOf(n.name) : [...by].sort((a, b) => b[1] - a[1])[0]?.[0] ?? 'other';
      return { name: n.name, path: join(at, n.name), kind: n.kind, size: n.total, category, grouped: false };
    };
    const several = (nodes: Node[], at: string): Part => ({
      name: '', path: at, kind: 'file', size: nodes.reduce((a, n) => a + n.total, 0), category: 'other', grouped: true,
    });
    const biggest = (n: Node) => [...(n.children?.values() ?? [])].sort((a, b) => b.total - a.total);
    const all = biggest(top);
    const shelves: Shelf[] = all.slice(0, 1000).map((n) => {
      const at = join(path, n.name);
      const inside = biggest(n).filter((c) => c.total > 0);
      const parts = inside.slice(0, 24).map((c) => part(c, at));
      if (inside.length > 24) parts.push(several(inside.slice(24), at));
      return { ...part(n, path), files: n.files, parts };
    });
    if (all.length > 1000) shelves.push({ ...several(all.slice(1000), path), files: all.length - 1000, parts: [] });
    return { bytes: top.total, files: top.files, shelves };
  },
  async topFiles({ location, path }, count) {
    scanned(location);
    return [...walk(find(location, path), path)].filter(([n]) => n.kind === 'file')
      .sort((a, b) => b[0].size - a[0].size).slice(0, count)
      .map(([n, p]): FileHit => ({ path: p, size: n.size, modified: n.modified, category: categoryOf(n.name) }));
  },
  async categories({ location, path }) {
    scanned(location);
    const by = new Map<Category, CategoryStat>();
    for (const [n] of walk(find(location, path), path)) {
      if (n.kind !== 'file') continue;
      const category = categoryOf(n.name);
      const stat = by.get(category) ?? { category, bytes: 0, files: 0 };
      stat.bytes += n.size;
      stat.files++;
      by.set(category, stat);
    }
    return [...by.values()].sort((a, b) => b.bytes - a.bytes);
  },

  async checkTransfer(kind, sources, destination) {
    await wait(250);
    const to = need(destination.location);
    if (to.readOnly) throw fail('readOnly', 'the share is read-only');
    if (sources.some((s) => s.location === destination.location && isWithin(destination.path, s.path)))
      throw fail('intoItself', 'the destination lies under the source', destination.path);
    const there = find(destination.location, destination.path).children;
    const free = to.space?.free ?? 0;
    const total = kind === 'move' && sources.every((s) => s.location === destination.location)
      ? { files: sources.length, bytes: 0 } : sum(sources);
    return { ...total, conflicts: sources.map((s) => nameOf(s.path)).filter((n) => there?.has(n)), free, fits: total.bytes <= free };
  },
  async startTransfer(kind, sources, destination, conflict: Conflict) {
    writable(destination.location);
    const total = sum(sources);
    const inside = kind === 'move' && sources.every((s) => s.location === destination.location);
    return run(kind, titleOf(sources), destination.location, {
      ...total, seconds: inside ? 0.3 : secondsFor(total.bytes), names: sources.map((s) => s.path),
      finish: (job) => {
        const there = find(destination.location, destination.path).children!;
        const report: OpReport = { files: 0, bytes: 0, skipped: [], unmeasured: false };
        for (const s of sources) {
          const node = find(s.location, s.path);
          let name = node.name;
          if (there.has(name)) {
            if (conflict === 'skip') {
              report.skipped.push({ path: s.path, reason: fail('alreadyExists', 'skipped as requested', s.path) });
              continue;
            }
            if (conflict === 'keepBoth') name = freeName(there, name);
          }
          if (inside && node.children) report.unmeasured = true;
          if (kind === 'move') remove(s);
          there.set(name, cloneNode(node, name));
          report.files += node.files;
          report.bytes += node.total;
          if (!inside) {
            spend(destination.location, node.total);
            if (kind === 'move') spend(s.location, -node.total);
          }
        }
        settle(destination.location, destination.path);
        job.report = report;
      },
    });
  },
  async startDelete(targets, permanent) {
    for (const t of targets) writable(t.location);
    const total = sum(targets);
    return run('delete', titleOf(targets), targets[0]!.location, {
      ...total, seconds: 0.8,
      finish: (job) => {
        for (const t of targets) {
          const node = remove(t);
          if (permanent) spend(t.location, -node.total);
        }
        job.report = { ...total, skipped: [], unmeasured: false };
      },
    });
  },

  async planArchive(target) {
    await wait(600);
    const location = need(target.location);
    const node = find(target.location, target.path);
    let packed = 0;
    for (const [n] of walk(node, '')) if (/\.(mkv|mp4|mov|m2ts|ts|jpe?g|png|flac|m4b|zip|gz)$/i.test(n.name)) packed += n.size;
    const free = location.space?.free ?? 0;
    return {
      files: node.files, bytes: node.total, free, fits: node.total <= free,
      alreadyCompressed: node.total ? packed / node.total : 0, suggestedName: `${node.name}.zip`,
    };
  },
  async startArchive(target, fileName, format) {
    writable(target.location);
    const location = need(target.location);
    checkName(fileName);
    const parent = parentOf(target.path);
    if (find(target.location, parent).children?.has(fileName)) throw fail('alreadyExists', 'File exists (os error 17)', fileName);
    const node = find(target.location, target.path);
    const plan = await demoApi.planArchive(target);
    return run('archive', node.name, target.location, {
      bytes: node.total, files: node.files, seconds: secondsFor(node.total) * 1.5 + 0.6, verify: true,
      names: [...walk(node, target.path)].slice(0, 400).map(([, p]) => p),
      finish: (job) => {
        const skipped = unreadableIn(node, target.path);
        const ratio = 1 - (1 - plan.alreadyCompressed) * (format === 'zip' ? 0.52 : 0.63) - 0.01;
        const archiveBytes = Math.round(node.total * ratio);
        find(target.location, parent).children!.set(fileName, file(fileName, archiveBytes, 0));
        settle(target.location, parent);
        spend(target.location, archiveBytes);
        const report: ArchiveReport = {
          source: target, archive: { location: target.location, path: join(parent, fileName) },
          files: node.files - skipped.length, sourceBytes: node.total, archiveBytes, skipped,
          canDeleteSource: skipped.length === 0, sourceToTrash: location.trash,
        };
        job.archive = report;
      },
    });
  },
  async deleteArchiveSource(jobId) {
    const report = jobs.get(jobId)?.archive;
    if (!report?.canDeleteSource) throw fail('unsupported', `job ${jobId} has no deletable source`);
    const node = find(report.source.location, report.source.path);
    return run('deleteSource', node.name, report.source.location, {
      bytes: node.total, files: node.files, seconds: 0.9,
      finish: (job) => {
        if (interrupt) {
          interrupt = false;
          throw fail('partlyDeleted', 'STATUS_CONNECTION_RESET after 41 files');
        }
        remove(report.source);
        if (!report.sourceToTrash) spend(report.source.location, -node.total);
        job.report = { files: node.files, bytes: node.total, skipped: [], unmeasured: false };
      },
    });
  },

  async startDuplicates(params) {
    refuseBusy();
    for (const p of params.places) need(p.location);
    const all = groupsIn(params);
    const found = all.filter((g) => compared.has(g.key));
    const fresh = all.filter((g) => !compared.has(g.key));
    const toScan = [...new Set(params.places.map((p) => p.location))].filter((id) => (scannedAt.get(id) ?? 0) < Date.now() - DAY);
    const files = fresh.reduce((a, g) => a + g.copies.length, 0);
    const bytes = fresh.reduce((a, g) => a + g.copies.length * g.size, 0);
    let shown = 0;
    let scan: Job | undefined;
    const id = run('duplicates', params.places.map((p) => nameOf(p.path) || need(p.location).label).join(', '), params.places[0]!.location, {
      bytes, files, seconds: 1 + (all.length ? (6 * fresh.length) / all.length : 0), open: toScan.length > 0,
      // Each scan is an operation of its own: a pause leaves it alone.
      hold: () => {
        if (scan?.error) throw scan.error;
        if (scan?.state === 'running') return scan.title;
        const next = toScan.shift();
        if (!next) return null;
        void demoApi.startScan(next).then((id) => (scan = jobs.get(id)));
        return need(next).label;
      },
      step: (job, part) => {
        const upTo = Math.floor(fresh.length * part);
        for (const g of fresh.slice(shown, upTo)) {
          compared.add(g.key);
          found.push(g);
        }
        job.progress = {
          bytesDone: Math.round(bytes * part), bytesTotal: bytes, filesDone: Math.round(files * part), filesTotal: files,
          current: fresh[Math.min(upTo, fresh.length - 1)]?.copies[0]!.path ?? '',
        };
        if (stopSearch && part > 0.5) {
          stopSearch = false;
          throw fail('unreachable', 'STATUS_CONNECTION_RESET');
        }
        if (upTo > shown) emitDuplicates();
        shown = upTo;
      },
      finish: (job) => {
        const skipped = params.places.flatMap((p) => unreadableIn(find(p.location, p.path), p.path));
        job.report = { files: found.reduce((a, g) => a + g.copies.length, 0), bytes: found.reduce((a, g) => a + gain(g), 0), skipped, unmeasured: false };
      },
    });
    search = { params: copyOf(params), id: ++searches, job: jobs.get(id)!, found, pairs: new Map() };
    emitDuplicates();
    return id;
  },
  async duplicates() {
    if (!search) return null;
    const { params, id, job, found } = search;
    found.sort((a, b) => gain(b) - gain(a));
    const pairs = pairsOf(search);
    return copyOf({
      params, search: id, job: job.id, state: job.state === 'running' ? 'running' : job.state === 'done' ? 'complete' : 'stopped',
      groups: found.length, files: found.reduce((a, g) => a + g.copies.length, 0), excess: found.reduce((a, g) => a + gain(g), 0),
      pairs: pairs.slice(0, 500).map(({ matches: _, ...p }) => p), morePairs: Math.max(0, pairs.length - 500),
      unpaired: found.filter((g) => g.copies.length > MAX_COPIES).length, sameFile: options.get('duplicates') === 'many' ? 12 : 0,
      top: groupPage(found, 0, 200),
    });
  },
  async duplicateGroups(id, from, count) {
    await wait(120);
    return copyOf(groupPage(current(id).found, from, count));
  },
  async pairFiles(id, pair, from, count) {
    await wait(120);
    return copyOf(cut(pairIn(current(id), pair).matches, from, count)
      .map(([g, a, b]) => ({ group: g.id, size: g.size, a: g.copies[a]!, b: g.copies[b]! })));
  },
  async planSetAside(request) {
    await wait(200);
    const { moves, ...plan } = movesOf(request);
    return { files: moves.length, bytes: moves.reduce((a, m) => a + m.size, 0), ...plan };
  },
  async setAside(request) {
    refuseBusy();
    const { moves } = movesOf(request);
    if (!moves.length) throw fail('unsupported', 'nothing to set aside');
    for (const id of new Set(moves.map((m) => m.copy.location))) writable(id);
    const s = search!;
    const bytes = moves.reduce((a, m) => a + m.size, 0);
    return run('setAside', nameOf(moves[0]!.copy.path) + (moves.length > 1 ? ` (+${moves.length - 1})` : ''), moves[0]!.copy.location, {
      bytes, files: moves.length, seconds: 1.2, names: moves.map((m) => m.copy.path),
      finish: (job) => {
        const at = Date.now();
        const report: OpReport = { files: 0, bytes: 0, skipped: [], unmeasured: false };
        const made = new Map<string, Aside>();
        for (const { group, copy, keep, size } of moves) {
          group.copies = group.copies.filter((c) => c !== copy);
          const missing = [copy, keep].find((c) => !exists(c));
          if (missing) {
            report.skipped.push({ path: copy.path, reason: fail(missing === copy ? 'notFound' : 'noOtherCopy', 'No such file or directory (os error 2)', missing.path) });
            continue;
          }
          let aside = made.get(copy.location);
          if (!aside) {
            const day = new Date(at).toISOString().slice(0, 19).replace('T', ' ').replaceAll(':', '.');
            aside = { batch: { id: `${at}-${made.size}`, location: copy.location, folder: `${ASIDE}/${day}`, at, files: 0, bytes: 0 }, items: [] };
            made.set(copy.location, aside);
          }
          put(copy.location, join(aside.batch.folder, copy.path), remove(copy));
          aside.items.push({ path: copy.path, size, keep });
          aside.batch.files++;
          aside.batch.bytes += size;
          report.files++;
          report.bytes += size;
        }
        asides = [...made.values(), ...asides];
        s.found = s.found.filter((g) => g.copies.length > 1);
        s.id = ++searches;
        s.pairs = new Map();
        job.report = report;
        emitDuplicates();
      },
    });
  },
  async asideBatches() {
    return copyOf(asides.map((a) => a.batch));
  },
  async asideFiles(id, from, count) {
    await wait(100);
    return cut(asideOf(id, false).items, from, count).map(({ path, size }) => ({ path, size }));
  },
  async restoreAside(id) {
    return runAside('restoreAside', id, ({ path }, location, from) => {
      if (exists({ location, path })) throw fail('alreadyExists', 'File exists (os error 17)', path);
      put(location, path, remove({ location, path: from }));
    });
  },
  async emptyAside(id) {
    return runAside('emptyAside', id, ({ size, keep }, location, from) => {
      if (!exists(keep)) throw fail('noOtherCopy', 'No such file or directory (os error 2)', keep.path);
      remove({ location, path: from });
      spend(location, -size);
    });
  },
  async forgetAside(id) {
    asides = asides.filter((a) => a.batch.id !== id);
  },
  onDuplicates(callback) {
    onDuplicates.add(callback);
    return () => onDuplicates.delete(callback);
  },

  async jobs() {
    return copyOf([...jobs.values()]);
  },
  async cancelJob(id) {
    const job = jobs.get(id);
    if (job?.state !== 'running') return;
    Object.assign(job, { state: 'cancelled', finishedAt: Date.now(), error: fail('cancelled', 'cancelled') });
    emitJob(job);
    if (job.kind === 'duplicates') emitDuplicates();
  },
  async dismissJob(id) {
    jobs.delete(id);
  },

  async about() {
    return { version: '0.3.0' };
  },
  async openLink(link) {
    if (options.get('links') === 'stop') throw fail('io', 'No application is associated with this address');
    console.info(`link: ${link}`);
  },

  async checkUpdate(asked) {
    await wait(asked ? 700 : 300);
    const how = options.get('update');
    if (!how) return null;
    if (how === 'offline') throw fail('unreachable', 'dns error: github.com');
    return {
      version: '0.4.0', current: '0.3.0', how: how === 'page' || how === 'password' ? how : 'direct',
      notes: '- Scans and archives can run on the server, over SSH\n- Faster listing of large folders\n- Fixed: the date of an archived folder was wrong',
      notesFr: '- L’analyse et la compression peuvent se faire sur le serveur, par SSH\n- Les grands dossiers s’ouvrent plus vite\n- Corrigé\u00a0: la date d’un dossier archivé était fausse',
    };
  },
  async installUpdate() {
    stopUpdate = false;
    const total = 9_236_434;
    for (let done = 0; done < total; done += 400_000) {
      await wait(90);
      if (stopUpdate) throw fail('cancelled', 'cancelled');
      onUpdate.forEach((f) => f({ done, total }));
    }
    await wait(300);
    throw fail('updateRefused', 'the signature verification failed');
  },
  async cancelUpdate() {
    stopUpdate = true;
  },
  async putOffUpdate() {},
  onUpdate(callback) {
    onUpdate.add(callback);
    return () => onUpdate.delete(callback);
  },

  async settings() {
    return copyOf(settings);
  },
  async saveSettings(next) {
    settings = copyOf(next);
    try {
      localStorage.setItem('arpent-demo', JSON.stringify(settings));
    } catch { /* kept until the page closes */ }
  },

  onJob(callback) {
    onJob.add(callback);
    return () => onJob.delete(callback);
  },
  onServers(callback) {
    onServers.add(callback);
    return () => onServers.delete(callback);
  },
  onClosing: () => () => {},
  async quit() {},
};
