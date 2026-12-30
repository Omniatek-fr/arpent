// Contract between the interface and the engine. The Tauri application implements
// `Api` with commands of the same name (snake_case) and events; `demo.ts` implements it
// with invented data, to work on the interface in a browser.

export type ErrorCode =
  | 'notFound' | 'alreadyExists' | 'accessDenied' | 'authRequired' | 'badCredentials'
  | 'unreachable' | 'noSpace' | 'readOnly' | 'invalidName' | 'notEmpty' | 'intoItself'
  | 'cancelled' | 'unsupported' | 'noTrash' | 'sourceChanged' | 'partlyDeleted' | 'partlyDeletedChanged' | 'verificationFailed'
  | 'busy' | 'updateRefused' | 'keyringUnavailable' | 'io';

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

export type JobKind = 'scan' | 'copy' | 'move' | 'delete' | 'archive' | 'deleteSource' | 'open';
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
