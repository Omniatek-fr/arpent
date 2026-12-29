// Invented data and simulated jobs, to work on the interface in a browser.
// Addresses belong to the range reserved for documentation (RFC 5737).
// ?keyring=off: no system keyring. ?deletion=stop: the first deletion of a source stops
// half-way.
import type {
  Api, ApiError, ArchiveReport, Category, CategoryStat, Conflict, Entry, EntryKind, ErrorCode, FileHit, Job, JobKind,
  Location, OpReport, ScanInfo, Server, Settings, Skipped, Space, Target, Tile,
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

function buildSystem(): Node {
  return dir('', [
    dir('Applications', ['Editor', 'Browser', 'Office', 'Maps', 'Player', 'Drawing'].map((n) =>
      dir(n, [
        file(`${n.toLowerCase()}.exe`, between(40, 260) * MB),
        ...series(12, (i) => `module-${two(i + 1)}.dll`, 2 * MB, 60 * MB),
        dir('resources', series(30, (i) => `pack-${two(i + 1)}.bin`, 1 * MB, 30 * MB)),
      ]))),
    dir('Users', [
      dir('camille', [
        dir('Desktop', [file('notes.txt', 4200), file('budget 2025.xlsx', 86_000), file('floor plan.pdf', 3.4 * MB)]),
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
  measure(root);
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
  return dir('', [
    dir('Desktop', series(18, (i) => `desktop-full-${two(i + 1)}.vbk`, 60 * GB, 140 * GB)),
    dir('Laptop', series(26, (i) => `laptop-${two(i + 1)}.zip`, 12 * GB, 40 * GB)),
    dir('Phones', series(12, (i) => `phone-${two(i + 1)}.tar.gz`, 4 * GB, 22 * GB)),
    file('old-server.img', 1.2 * TB, 1600),
  ]);
}

const buildFamily = () =>
  dir('', [photos(), dir('Documents', series(210, (i) => `document-${two(i + 1)}.pdf`, 90_000, 14 * MB))]);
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
const find = (location: string, path: string): Node => {
  let node = tree(location);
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
const cloneNode = (n: Node, name = n.name): Node => ({
  ...n, name, children: n.children && new Map([...n.children].map(([k, c]) => [k, cloneNode(c)])),
});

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

/** Squarified layout (Bruls, Huizing, van Wijk). */
function squarify(sizes: number[], x: number, y: number, w: number, h: number): [number, number, number, number][] {
  const out: [number, number, number, number][] = [];
  let rest = sizes.reduce((a, b) => a + b, 0);
  let i = 0;
  while (i < sizes.length && w > 0 && h > 0 && rest > 0) {
    const side = Math.min(w, h);
    const scale = (w * h) / rest;
    let sum = 0;
    let worst = Infinity;
    let end = i;
    while (end < sizes.length) {
      const next = sum + sizes[end]!;
      const thick = (next * scale) / side;
      const ratio = Math.max((sizes[i]! * scale) / thick ** 2, thick ** 2 / (sizes[end]! * scale));
      if (ratio > worst) break;
      worst = ratio;
      sum = next;
      end++;
    }
    const thick = (sum * scale) / side;
    let offset = 0;
    for (; i < end; i++) {
      const length = (sizes[i]! * scale) / thick;
      out.push(w >= h ? [x, y + offset, thick, length] : [x + offset, y, length, thick]);
      offset += length;
    }
    if (w >= h) (x += thick), (w -= thick);
    else (y += thick), (h -= thick);
    rest -= sum;
  }
  return out;
}

function layout(node: Node, path: string, x: number, y: number, w: number, h: number, depth: number, out: Tile[]) {
  const items = [...(node.children?.values() ?? [])].filter((c) => c.total > 0).sort((a, b) => b.total - a.total);
  const total = items.reduce((a, c) => a + c.total, 0);
  if (!total) return;
  const minArea = 14;
  let keep = items.findIndex((c) => (c.total / total) * w * h < minArea);
  if (keep < 0) keep = items.length;
  const small = items.slice(keep).reduce((a, c) => a + c.total, 0);
  const sizes = items.slice(0, keep).map((c) => c.total);
  if (small) sizes.push(small);
  squarify(sizes, x, y, w, h).forEach(([tx, ty, tw, th], i) => {
    const c = items[i];
    if (i >= keep || !c) {
      out.push({ x: tx, y: ty, w: tw, h: th, depth, name: '', path, kind: 'other', size: small, category: 'other', grouped: true });
      return;
    }
    const p = join(path, c.name);
    out.push({ x: tx, y: ty, w: tw, h: th, depth, name: c.name, path: p, kind: c.kind, size: c.total, category: categoryOf(c.name), grouped: false });
    if (c.children && tw > 26 && th > 32) layout(c, p, tx + 2, ty + 17, tw - 4, th - 19, depth + 1, out);
    else if (c.children && tw > 8 && th > 8) layout(c, p, tx + 1, ty + 1, tw - 2, th - 2, depth + 1, out);
  });
}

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
  const start = performance.now();
  const timer = setInterval(() => {
    if (job.state !== 'running') return clearInterval(timer);
    const whole = Math.min(1, (performance.now() - start) / (work.seconds * 1000));
    const part = work.verify ? Math.min(1, whole * 2) : whole;
    if (work.verify && whole >= 0.5) job.phase = 'verifying';
    job.progress.bytesDone = Math.round(work.bytes * (work.verify ? 2 : 1) * whole);
    job.progress.filesDone = Math.round(work.files * part);
    job.progress.current = names[Math.min(names.length - 1, Math.floor(part * names.length))] ?? '';
    if (whole >= 1) {
      clearInterval(timer);
      job.finishedAt = Date.now();
      try {
        job.state = 'done';
        work.finish(job);
      } catch (e) {
        job.state = 'failed';
        job.error = e as ApiError;
      }
    }
    emitJob(job);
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

let interrupt = options.get('deletion') === 'stop';
let settings: Settings = { language: 'auto', theme: 'auto', showHidden: false, discovery: true };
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
  async treemap({ location, path }, width, height) {
    scanned(location);
    const out: Tile[] = [];
    layout(find(location, path), path, 0, 0, width, height, 0, out);
    return out;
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

  async jobs() {
    return copyOf([...jobs.values()]);
  },
  async cancelJob(id) {
    const job = jobs.get(id);
    if (job?.state !== 'running') return;
    Object.assign(job, { state: 'cancelled', finishedAt: Date.now(), error: fail('cancelled', 'cancelled') });
    emitJob(job);
  },
  async dismissJob(id) {
    jobs.delete(id);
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
