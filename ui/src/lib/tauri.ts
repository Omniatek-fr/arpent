import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Api, Job, Server } from './api';

/** `listen` answers later; the returned function works before that too. */
function on<T>(event: string, callback: (payload: T) => void): () => void {
  const stop = listen<T>(event, (e) => callback(e.payload));
  return () => void stop.then((off) => off());
}

export const tauriApi: Api = {
  localLocations: () => invoke('local_locations'),

  servers: () => invoke('servers'),
  discover: () => invoke('discover'),
  addServer: (address) => invoke('add_server', { address }),
  connectServer: (id, credentials) => invoke('connect_server', { id, credentials }),
  forgetServer: (id) => invoke('forget_server', { id }),

  list: (target) => invoke('list', { target }),
  createDir: (parent, name) => invoke('create_dir', { parent, name }),
  rename: (target, newName) => invoke('rename', { target, newName }),
  openFile: (target) => invoke('open_file', { target }),
  revealInSystem: (target) => invoke('reveal_in_system', { target }),

  startScan: (location) => invoke('start_scan', { location }),
  scanInfo: (location) => invoke('scan_info', { location }),
  contents: (target) => invoke('contents', { target }),
  topFiles: (target, count) => invoke('top_files', { target, count }),
  categories: (target) => invoke('categories', { target }),

  checkTransfer: (kind, sources, destination) => invoke('check_transfer', { kind, sources, destination }),
  startTransfer: (kind, sources, destination, conflict) =>
    invoke('start_transfer', { kind, sources, destination, conflict }),
  startDelete: (targets, permanent) => invoke('start_delete', { targets, permanent }),

  planArchive: (target) => invoke('plan_archive', { target }),
  startArchive: (target, name, format) => invoke('start_archive', { target, name, format }),
  deleteArchiveSource: (jobId) => invoke('delete_archive_source', { jobId }),

  startDuplicates: (params) => invoke('start_duplicates', { params }),
  duplicates: () => invoke('duplicates'),
  duplicateGroups: (search, from, count) => invoke('duplicate_groups', { search, from, count }),
  pairFiles: (search, pair, from, count) => invoke('pair_files', { search, pair, from, count }),
  planSetAside: (request) => invoke('plan_set_aside', { request }),
  setAside: (request) => invoke('set_aside', { request }),
  asideBatches: () => invoke('aside_batches'),
  asideFiles: (id, from, count) => invoke('aside_files', { id, from, count }),
  restoreAside: (id) => invoke('restore_aside', { id }),
  emptyAside: (id) => invoke('empty_aside', { id }),
  forgetAside: (id) => invoke('forget_aside', { id }),
  onDuplicates: (callback) => on<null>('duplicates', () => callback()),

  jobs: () => invoke('jobs'),
  cancelJob: (id) => invoke('cancel_job', { id }),
  dismissJob: (id) => invoke('dismiss_job', { id }),

  about: () => invoke('about'),
  openLink: (link) => invoke('open_link', { link }),
  checkUpdate: (asked) => invoke('check_update', { asked }),
  installUpdate: () => invoke('install_update'),
  cancelUpdate: () => invoke('cancel_update'),
  putOffUpdate: (version) => invoke('put_off_update', { version }),
  onUpdate: (callback) => on<{ done: number; total: number | null }>('update', callback),

  settings: () => invoke('settings'),
  saveSettings: (settings) => invoke('save_settings', { settings }),

  onJob: (callback) => on<Job>('job', callback),
  onServers: (callback) => on<Server[]>('servers', callback),
  onClosing: (callback) => on<number>('closing', callback),
  quit: () => invoke('quit'),
};
