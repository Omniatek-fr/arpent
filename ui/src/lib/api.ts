// Contract between the interface and the engine. The Tauri application implements
// `Api` with commands of the same name (snake_case) and events; `demo.ts` implements it
// with invented data, to work on the interface in a browser.

export type ErrorCode =
  | 'notFound' | 'alreadyExists' | 'accessDenied' | 'authRequired' | 'badCredentials'
  | 'unreachable' | 'noSpace' | 'readOnly' | 'invalidName' | 'notEmpty' | 'intoItself'
  | 'cancelled' | 'unsupported' | 'noTrash' | 'sourceChanged' | 'partlyDeleted' | 'partlyDeletedChanged' | 'verificationFailed'
  | 'sameFile' | 'fileChanged' | 'noOtherCopy' | 'busy' | 'updateRefused' | 'keyringUnavailable' | 'io';

/** Every rejected promise carries this. */
export interface ApiError { code: ErrorCode; detail: string; path: string | null }

export interface Space { total: number; free: number }
export type LocationKind = 'fixed' | 'removable' | 'networkMount' | 'smb';
export interface Location {
  id: string; kind: LocationKind; label: string; address: string;
  fsType: string | null; space: Space | null; spaceGroup: string | null; readOnly: boolean;
  /** Deleted items can go to the system trash. */
  trash: boolean;
}

/** How the server is opened. `required`: it wants a user name and a password. */
export type ServerAccess = 'unknown' | 'guest' | 'session' | 'saved' | 'required';
export interface Server {
  id: string; name: string; address: string;
  /** Added by hand: kept even when it is off. */
  manual: boolean;
  state: 'idle' | 'connecting' | 'connected' | 'offline';
  access: ServerAccess; username: string | null;
  /** The name now answers at another address, which anybody can announce: a password goes
   *  there only if the user saw it, see `Credentials.address`. */
  seenAt: string | null;
  shares: Location[]; error: ApiError | null;
}
export interface Credentials {
  username: string; password: string; remember: boolean;
  /** `seenAt` as the dialog showed it, to sign in there. */
  address: string | null;
}

export type EntryKind = 'file' | 'dir' | 'symlink' | 'other';
export interface Entry {
  name: string; kind: EntryKind; size: number; onDisk: number;
  modified: number | null; hidden: boolean; addressable: boolean;
  /** Folder already scanned: total under it. `null` if unknown. */
  total: number | null; files: number | null;
}
export interface Target { location: string; path: string }

export interface ScanInfo {
  location: string; finishedAt: number; files: number; dirs: number; bytes: number;
  /** Folders that could not be read. */
  unreadable: number;
}
export type Category =
  | 'video' | 'image' | 'audio' | 'document' | 'archive' | 'diskImage' | 'code' | 'program' | 'other';
/** An item drawn in the cabinet. */
export interface Part {
  /** Empty for grouped items, whose `path` is the folder that holds them. */
  name: string; path: string; kind: EntryKind; size: number;
  /** For a folder, what takes the most space in it. */
  category: Category;
  grouped: boolean;
}
export interface Shelf extends Part {
  /** Files under a folder; number of items of a grouped shelf. */
  files: number;
  /** What a folder holds directly, biggest first, the smallest ones grouped. */
  parts: Part[];
}
/** One level of a folder, biggest first. At most 1000 shelves, then a grouped one. */
export interface Contents { bytes: number; files: number; shelves: Shelf[] }
export interface FileHit { path: string; size: number; modified: number | null; category: Category }
export interface CategoryStat { category: Category; bytes: number; files: number }

export type Conflict = 'skip' | 'keepBoth' | 'replace';
export interface TransferCheck {
  files: number; bytes: number;
  /** Names already present in the destination folder. */
  conflicts: string[];
  free: number; fits: boolean;
}
export type ArchiveFormat = 'zip' | 'sevenZ';
export interface ArchivePlan {
  files: number; bytes: number; free: number;
  /** False: the free space may be too small; the job stops cleanly if it is. */
  fits: boolean;
  /** Share (0 to 1) of bytes in types that are already compressed. */
  alreadyCompressed: number;
  suggestedName: string;
}
export interface Skipped { path: string; reason: ApiError }
export interface OpReport {
  files: number; bytes: number; skipped: Skipped[];
  /** Whole folders were moved without being measured: the figures say nothing. */
  unmeasured: boolean;
}
export interface ArchiveReport {
  source: Target; archive: Target; files: number;
  sourceBytes: number; archiveBytes: number; skipped: Skipped[];
  /** Everything is in the archive, and it was read back: the source may be deleted. */
  canDeleteSource: boolean;
  /** Whether the source goes to the trash (local disk) or is deleted for good. */
  sourceToTrash: boolean;
}

export type JobKind =
  | 'scan' | 'copy' | 'move' | 'delete' | 'archive' | 'deleteSource' | 'open'
  | 'duplicates' | 'setAside' | 'restoreAside' | 'emptyAside';
export interface Progress {
  bytesDone: number; bytesTotal: number; filesDone: number; filesTotal: number; current: string;
}
export interface Job {
  id: number; kind: JobKind; title: string; location: string;
  state: 'running' | 'done' | 'failed' | 'cancelled';
  /** Archive only: writing, then reading back. */
  phase: 'working' | 'verifying';
  progress: Progress; startedAt: number; finishedAt: number | null;
  error: ApiError | null;
  report: OpReport | null; archive: ArchiveReport | null;
}

export interface Settings {
  language: 'auto' | 'fr' | 'en'; theme: 'auto' | 'light' | 'dark';
  showHidden: boolean; discovery: boolean;
  /** Folders open in place, below their row, instead of replacing the list. */
  tree: boolean;
  /** Look for a new version once a day. */
  updates: boolean;
}

export interface DuplicateParams {
  /** Whole locations (empty path) or folders. */
  places: Target[]; minSize: number;
  /** Also between different disks: such copies are often backups. */
  across: boolean;
}
export interface Copy { location: string; path: string; modified: number | null }
export interface Side { location: string; path: string }
/** Two folders with files in common; `a` and `b` can be the same folder. */
export interface DuplicatePair {
  id: number; a: Side; b: Side; files: number; bytes: number;
  /** Files of the size searched for under each folder, to say "3,200 of 3,450". `null`: not known. */
  filesInA: number | null; filesInB: number | null;
  /** All files under each folder, those that the search left out too (too small, several names,
   * only in the cloud, in a trash). */
  allInA: number | null; allInB: number | null;
  /** Lines that `pairFiles` gives, in all. More than `files` if a side has several copies of a
   * file. If `a` and `b` are the same folder, `files` counts every copy that would go. */
  rows: number;
  /** One of the folders looks like an installed program: it may need each of its files. */
  program: boolean;
  acrossDisks: boolean;
}
/** `copies`: the first 100 of `count`. The others stay in place. */
export interface DuplicateGroup { id: number; size: number; count: number; copies: Copy[] }
export interface DuplicateResults {
  params: DuplicateParams;
  /** Changes with each search and after files were set aside. A call with an older value fails
   * with `notFound`: ask for the results again. */
  search: number;
  /** Its job: progress, error, and in `report` the `files` and `excess` below, with the files that
   * could not be read. */
  job: number;
  state: 'running' | 'complete' | 'stopped';
  groups: number; files: number;
  /** Bytes that would be free with a single copy of each file. */
  excess: number;
  /** Most bytes first, at most 500. */
  pairs: DuplicatePair[]; morePairs: number;
  /** Groups that have too many copies to be shown as pairs: only in the list of files. */
  unpaired: number;
  /** Files left out because they have the same number on their disk as a file of another
   * location: one file seen by two ways, or a disk cloned from the other. */
  sameFile: number;
  /** Groups most to gain first, at most 200: the rest with `duplicateGroups`. */
  top: DuplicateGroup[];
}
export interface MatchedFile { group: number; size: number; a: Copy; b: Copy }
/** What to set aside. In a pair: every common file of one side. `remove`: positions in `copies`. */
export type SetAsideRequest =
  | { search: number; pair: number; side: 'a' | 'b' }
  | { search: number; groups: { id: number; remove: number[] }[] };
/** What the request would do, to show before asking. */
export interface SetAsidePlan {
  files: number; bytes: number;
  /** Files that stay because no other copy would be left. */
  kept: number;
  program: boolean; acrossDisks: boolean;
}
/** Files set aside together: they are in `folder`, still on their disk. */
export interface AsideBatch { id: string; location: string; folder: string; at: number; files: number; bytes: number }

export interface About { version: string }
/** `components`: the licences of the software that Arpent is built with. */
export type Link = 'omniatek' | 'source' | 'issues' | 'download' | 'components';
/** A newer version. `how`: Arpent replaces itself; the same after the password of an
 *  administrator; or only from the download page. */
export interface UpdateInfo {
  version: string; current: string; notes: string; notesFr: string | null;
  how: 'direct' | 'password' | 'page';
}

export interface Api {
  localLocations(): Promise<Location[]>;

  servers(): Promise<Server[]>;
  /** Looks for servers again. Results arrive with the `servers` event. */
  discover(): Promise<void>;
  addServer(address: string): Promise<Server>;
  /** Without credentials: saved ones, then guest. Rejects with `authRequired`. */
  connectServer(id: string, credentials: Credentials | null): Promise<Server>;
  /** Forgets the server and its saved password. */
  forgetServer(id: string): Promise<void>;

  list(target: Target): Promise<Entry[]>;
  createDir(parent: Target, name: string): Promise<void>;
  rename(target: Target, newName: string): Promise<void>;
  /** Opens with the system application; a file on a share is first copied to a cache. */
  openFile(target: Target): Promise<void>;
  /** Local locations only. */
  revealInSystem(target: Target): Promise<void>;

  startScan(location: string): Promise<number>;
  scanInfo(location: string): Promise<ScanInfo | null>;
  /** Rejects with `notFound` when the folder is not in the scan. */
  contents(target: Target): Promise<Contents>;
  topFiles(target: Target, count: number): Promise<FileHit[]>;
  categories(target: Target): Promise<CategoryStat[]>;

  checkTransfer(kind: 'copy' | 'move', sources: Target[], destination: Target): Promise<TransferCheck>;
  startTransfer(kind: 'copy' | 'move', sources: Target[], destination: Target, conflict: Conflict): Promise<number>;
  /** `permanent: false` needs a location with a trash (local). */
  startDelete(targets: Target[], permanent: boolean): Promise<number>;

  planArchive(target: Target): Promise<ArchivePlan>;
  startArchive(target: Target, name: string, format: ArchiveFormat): Promise<number>;
  /** Deletes the source of a finished archive job, after checking that nothing changed. */
  deleteArchiveSource(jobId: number): Promise<number>;

  /** Scans first the places that were never scanned. Stopping the job loses nothing: the same
   * search started again does not read the same files twice. */
  startDuplicates(params: DuplicateParams): Promise<number>;
  /** `null` before the first search. The event `duplicates` tells that it changed. */
  duplicates(): Promise<DuplicateResults | null>;
  /** Every list is cut at 1000 items a call. This one can be shorter than asked before the end,
   * when the groups have many copies; it is empty only at the end. */
  duplicateGroups(search: number, from: number, count: number): Promise<DuplicateGroup[]>;
  pairFiles(search: number, pair: number, from: number, count: number): Promise<MatchedFile[]>;
  planSetAside(request: SetAsideRequest): Promise<SetAsidePlan>;
  /** `busy` while a search or another of these operations is running. The report of the job tells
   * what stayed in place, and why. */
  setAside(request: SetAsideRequest): Promise<number>;
  asideBatches(): Promise<AsideBatch[]>;
  asideFiles(id: string, from: number, count: number): Promise<{ path: string; size: number }[]>;
  /** Fails with `notFound` if `folder` is not there: disk unplugged, or folder deleted. */
  restoreAside(id: string): Promise<number>;
  /** Deletes for good, after comparing each file with the copy that was kept. */
  emptyAside(id: string): Promise<number>;
  /** Takes the batch out of the list without touching any file. */
  forgetAside(id: string): Promise<void>;
  onDuplicates(callback: () => void): () => void;

  jobs(): Promise<Job[]>;
  cancelJob(id: number): Promise<void>;
  dismissJob(id: number): Promise<void>;

  about(): Promise<About>;
  openLink(link: Link): Promise<void>;

  /** Not `asked`: at most once a day, not if the user turned it off or put it off. */
  checkUpdate(asked: boolean): Promise<UpdateInfo | null>;
  /** Downloads, checks the signature, installs. Arpent then closes and starts again: this
   *  only comes back with an error. */
  installUpdate(): Promise<void>;
  /** During the download only. */
  cancelUpdate(): Promise<void>;
  putOffUpdate(version: string): Promise<void>;
  onUpdate(callback: (download: { done: number; total: number | null }) => void): () => void;

  settings(): Promise<Settings>;
  saveSettings(settings: Settings): Promise<void>;

  onJob(callback: (job: Job) => void): () => void;
  onServers(callback: (servers: Server[]) => void): () => void;
  /** The user closed the window while this many jobs were running: it stays open. */
  onClosing(callback: (running: number) => void): () => void;
  /** Cancels the jobs and closes. */
  quit(): Promise<void>;
}
