# Arpent

*Made by [Omniatek](https://omniatek.fr).*

See the space of every disk of your computer and every share of your network in one window, find what fills them, and get room back.

*[Lire en français](README.fr.md)*

![All the disks and shares, with their free space](docs/screenshots/storage.png)

Arpent is a desktop application for Linux and Windows. An *arpent* is an old French unit of land; *arpenter* means to survey.

## What it does

- **One view of all your storage.** Local disks, mounted network folders and SMB shares, with used and free space. Two shares of the same disk count once.
- **Finds your servers** (mDNS and WS-Discovery), or takes a name or an address. No system mount and no administrator rights: Arpent speaks SMB 2 and 3 itself.
- **Shows what takes the space**: each folder drawn as a cabinet, where a shelf is as thick as its content is big, the largest files, a breakdown by type. Browse folders one by one, or open them in place as a tree. The last scan is kept, even when the server is off.
- **Manages files** between any two places: copy, move, rename, delete, new folder.
- **Turns a folder into an archive**, on the same disk: ZIP or 7z. Arpent reads the archive back, compares it with the folder, then asks whether to delete the source.

![A folder as a cabinet, beside the tree](docs/screenshots/cabinet.png)

## How your files are protected

- Nothing is replaced without a choice: skip, keep both, or replace.
- A file is written under a temporary name, and takes its real name once complete.
- Moving to another disk deletes the source only after the copy was checked.
- The source of an archive can only be deleted if everything is in the archive, and only if nothing changed since. If a single file differs, nothing is deleted.
- Symbolic links are never followed.
- On a local disk, deleted items go to the trash. **Network shares have no trash, nor do USB sticks on Windows: there, deleting is permanent.** The dialog says so each time.

## Passwords

They go to the keyring of your system: Credential Manager on Windows, Secret Service (GNOME Keyring, KWallet, KeePassXC) on Linux. Without a keyring, Arpent keeps them in memory until it closes. A saved password is only sent to the address it was typed for, and Arpent uses it to reconnect at each start. Arpent sends no data to anyone.

## Install

Installers are on the [releases page](https://github.com/Omniatek-fr/arpent/releases).

| System | File |
|---|---|
| Debian 12, Ubuntu 22.04, Mint 21 or later | `.deb` |
| Other Linux distributions | `.AppImage` |
| Windows 10 and 11 | `-setup.exe` |

The Windows installer is not signed: SmartScreen shows a warning at the first start.

## Limits

- SMB 1, Kerberos and DFS links are not supported.
- Compressing a folder of a share reads and writes through your computer. Running it on the server over SSH is planned.
- Videos, photos and existing archives barely compress. The dialog tells you before you start.
- A Samba server that follows symbolic links hides them from its clients. Arpent recognises linked folders before it deletes, moves or archives, and leaves them alone. If a link points to a folder next to it (`latest` to `2026-12`), nothing tells which of the two is the link: both are left alone, but if you open either of them and delete its content, you delete the real files. Linked files cannot be recognised.
- Samba shows the names that Windows does not accept (`Alien: 2.mkv`) as a short alias (`ATGFNN~Y.MKV`). Arpent can rename or delete these items and move them inside the share, but does not copy or archive them, because their real names would be lost.

## Build

You need Rust 1.93 or later, Node 22 or later, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
cd ui && npm ci && cd ..
cargo install tauri-cli --locked
cd crates/app && cargo tauri build
```

`cd ui && npm run dev` opens the interface in a browser with invented data. `cargo test --workspace` starts a throwaway Samba server on the loopback interface if `smbd` is installed. The layout of the code is described in [ARCHITECTURE.md](ARCHITECTURE.md).

## License

[MIT](LICENSE). The name and the logo of Omniatek are not covered by this license. The licenses of the components are in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
