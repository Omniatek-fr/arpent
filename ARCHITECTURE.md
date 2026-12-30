# Architecture

```
crates/engine   everything that is not interface; synchronous, no Tauri
  fs/           the Volume trait; local disks; SMB client
  scan/         sizes of folders, content of a folder by size, saved scans
  ops/          copy, move, delete
  archive/      ZIP and 7z, read back and compared
  dups/         duplicate files: search, folders in common, set aside, put back, empty
  discovery     mDNS and WS-Discovery
  credentials   system keyring
  settings      settings and known servers
crates/app      the application
  servers       known servers, sign-in, shares
  jobs          long operations: one thread each, progress events
  core          what the interface can ask
  duplicates    results of the search of duplicates, what to set aside
  opened        temporary copies of the files opened from a share
  main          Tauri commands, which only forward to core
ui              Svelte interface; src/lib/api.ts is the contract with crates/app
e2e             drives the real application on a throwaway Samba server
```

Everything goes through `fs::Volume`: scans, copies and archives do not know whether they work on a disk or on a share. Another kind of storage is one more implementation of this trait.

Rules that keep files safe, to respect in any change:

- `create_new` and `rename` of a volume never replace anything. Replacing is a decision taken in `ops`.
- An operation that deletes, moves or archives lists folders with `list_own`, never with `list`: some servers show links as ordinary folders.
- Such an operation first calls `check_own_ancestors`, and one that copies or archives leaves out the names for which `is_alias` is true: the server hides their real name.
- Data is only considered written once `WriteStream::finish` returned `Ok`.
- `archive::delete_source` compares the folder with the manifest of the archive before it deletes anything. Once a deletion has begun, a new attempt accepts what is already gone, and nothing else.
- Two locations can lead to the same folder. See `refuse_same_folder` in `core`.
- A duplicate is never deleted directly: `dups` moves it inside its disk, writes in a journal before each batch of moves, and deletes it later, after comparing it byte by byte with the copy that was kept. Hashes only serve to propose.
- After such a move, the kept copy must still open: else both paths led to one file, which is put back. `Volume::identity` finds most of these cases earlier.
- A password never appears in an error, a log or a settings file.
