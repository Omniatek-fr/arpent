# Arpent

*Made by [Omniatek](https://omniatek.fr).*

See the space of every disk of your computer and every share of your network in one window, find what fills them, and get room back.

**English** · [Français](#français)

![All the disks and shares, with their free space](docs/screenshots/storage.png)

Arpent is a desktop application for Linux and Windows. An *arpent* is an old French unit of land; *arpenter* means to survey.

## What it does

- **One view of all your storage.** Local disks, mounted network folders and SMB shares, with used and free space. Two shares of the same disk count once.
- **Finds your servers** (mDNS and WS-Discovery), or takes a name or an address. No system mount and no administrator rights: Arpent speaks SMB 2 and 3 itself.
- **Shows what takes the space**: each folder drawn as a cabinet, where a shelf is as thick as its content is big, the largest files, a breakdown by type. Browse folders one by one, or open them in place as a tree. The last scan is kept, even when the server is off.
- **Manages files** between any two places: copy, move, rename, delete, new folder.
- **Turns a folder into an archive**, on the same disk: ZIP or 7z. Arpent reads the archive back, compares it with the folder, then asks whether to delete the source.
- **Finds duplicate files**, inside a folder, a disk or several disks, and shows the folders that have files in common. The copies you choose are set aside in a folder of the same disk: put them all back, or empty it to free the space. At least one copy always stays, and it is compared in full before anything is deleted.

![A folder as a cabinet, beside the tree](docs/screenshots/cabinet.png)

![Two folders with files in common: choose the one to keep](docs/screenshots/duplicates.png)

## How your files are protected

- Nothing is replaced without a choice: skip, keep both, or replace.
- A file is written under a temporary name, and takes its real name once complete.
- Moving to another disk deletes the source only after the copy was checked.
- The source of an archive can only be deleted if everything is in the archive, and only if nothing changed since. If a single file differs, nothing is deleted.
- Symbolic links are never followed.
- On a local disk, deleted items go to the trash. **Network shares have no trash, nor do USB sticks on Windows: there, deleting is permanent.** The dialog says so each time.

## Passwords

They go to the keyring of your system: Credential Manager on Windows, Secret Service (GNOME Keyring, KWallet, KeePassXC) on Linux. Without a keyring, Arpent keeps them in memory until it closes. A saved password is only sent to the address it was typed for, and Arpent uses it to reconnect at each start.

## Updates and privacy

Once a day, Arpent asks GitHub for the number of the latest version, and tells you if there is a new one. GitHub then sees your internet address, as when you open its site. Nothing is installed without your agreement, and only packages signed by Omniatek are accepted. You can turn the check off in the settings. Arpent sends nothing about you or your files.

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

---

## Français

*Conçu et développé par [Omniatek](https://omniatek.fr).*

Voyez dans une seule fenêtre l'espace de tous les disques de votre ordinateur et de tous les partages de votre réseau, trouvez ce qui les remplit et récupérez de la place.

[English](#arpent) · **Français**

![Tous les disques et partages, avec leur espace libre](docs/screenshots/storage-fr.png)

Arpent est une application de bureau pour Linux et Windows. L'arpent est une ancienne mesure de surface ; arpenter, c'est mesurer un terrain.

### Fonctions

- **Une vue de tout le stockage.** Disques locaux, dossiers réseau montés et partages SMB, avec l'espace pris et l'espace libre. Deux partages d'un même disque comptent une fois.
- **Recherche des serveurs** (mDNS et WS-Discovery), ou ajout par nom ou adresse. Ni montage système ni droits d'administrateur : Arpent parle lui-même SMB 2 et 3.
- **Ce qui prend la place** : chaque dossier dessiné comme une armoire, où une étagère est aussi épaisse que son contenu est gros, plus gros fichiers, répartition par type. Les dossiers se parcourent un par un ou se déplient en arborescence. La dernière analyse reste disponible, même serveur éteint.
- **Gestion des fichiers** entre deux lieux quelconques : copier, déplacer, renommer, supprimer, créer un dossier.
- **Un dossier devient une archive**, sur le même disque : ZIP ou 7z. Arpent relit l'archive, la compare au dossier, puis demande s'il faut supprimer la source.
- **Recherche des doublons**, dans un dossier, un disque ou plusieurs disques, avec les dossiers qui ont des fichiers en commun. Les copies choisies sont mises de côté dans un dossier du même disque : vous pouvez tout remettre, ou vider ce dossier pour libérer la place. Il reste toujours au moins un exemplaire, et il est comparé en entier avant toute suppression.

![Un dossier en armoire, à côté de l'arborescence](docs/screenshots/cabinet-fr.png)

![Deux dossiers avec des fichiers en commun : choisissez celui à garder](docs/screenshots/duplicates-fr.png)

### Protection des fichiers

- Aucun remplacement sans choix : passer, garder les deux ou remplacer.
- Un fichier s'écrit sous un nom provisoire et prend son vrai nom une fois complet.
- Un déplacement vers un autre disque supprime la source après contrôle de la copie.
- La source d'une archive se supprime seulement si l'archive contient tout et si rien n'a changé depuis. Au moindre écart, rien n'est supprimé.
- Les liens symboliques ne sont jamais suivis.
- Sur un disque local, les éléments supprimés vont à la corbeille. **Un partage réseau n'a pas de corbeille, une clé USB sous Windows non plus : la suppression y est définitive.** La fenêtre le rappelle à chaque fois.

### Mots de passe

Ils vont dans le trousseau du système : Gestionnaire d'identifiants sous Windows, Secret Service (GNOME Keyring, KWallet, KeePassXC) sous Linux. Sans trousseau, Arpent les garde en mémoire jusqu'à sa fermeture. Un mot de passe mémorisé est envoyé seulement à l'adresse pour laquelle il a été saisi ; Arpent s'en sert pour se reconnecter à chaque démarrage.

### Mises à jour et vie privée

Une fois par jour, Arpent demande à GitHub le numéro de la dernière version, et vous prévient s'il y en a une nouvelle. GitHub voit alors votre adresse Internet, comme lorsque vous ouvrez son site. Rien ne s'installe sans votre accord, et seuls les paquets signés par Omniatek sont acceptés. La vérification se coupe dans les réglages. Arpent n'envoie rien sur vous ni sur vos fichiers.

### Installation

Les installateurs sont sur la [page des versions](https://github.com/Omniatek-fr/arpent/releases).

| Système | Fichier |
|---|---|
| Debian 12, Ubuntu 22.04, Mint 21 ou plus récent | `.deb` |
| Autres distributions Linux | `.AppImage` |
| Windows 10 et 11 | `-setup.exe` |

L'installateur Windows n'est pas signé : SmartScreen affiche un avertissement au premier lancement.

### Limites

- SMB 1, Kerberos et les liens DFS ne sont pas pris en charge.
- Compresser un dossier d'un partage fait passer les données par votre ordinateur. L'exécution sur le serveur, par SSH, est prévue.
- Vidéos, photos et archives existantes se compressent très peu. La fenêtre l'indique avant de commencer.
- Un serveur Samba qui suit les liens symboliques les cache à ses clients. Arpent reconnaît les dossiers liés avant de supprimer, déplacer ou archiver, et n'y touche pas. Si un lien mène à un dossier voisin (`latest` vers `2026-12`), rien n'indique lequel des deux est le lien : Arpent ne touche à aucun des deux, mais si vous ouvrez l'un d'eux et supprimez son contenu, vous supprimez les vrais fichiers. Les fichiers liés ne sont pas reconnaissables.
- Samba montre les noms que Windows n'accepte pas (`Alien: 2.mkv`) sous un alias court (`ATGFNN~Y.MKV`). Arpent peut renommer ou supprimer ces éléments et les déplacer dans le partage, mais il ne les copie pas et ne les archive pas, car leur vrai nom serait perdu.

### Compilation

Il faut Rust 1.93 ou plus récent, Node 22 ou plus récent et les [prérequis de Tauri](https://v2.tauri.app/start/prerequisites/). Les commandes sont dans la partie [Build](#build).

### Licence

[MIT](LICENSE). Le nom et le logo d'Omniatek ne sont pas couverts par cette licence. Les licences des composants sont dans [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
