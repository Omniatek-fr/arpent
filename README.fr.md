# Arpent

*Conçu et développé par [Omniatek](https://omniatek.fr).*

Voyez dans une seule fenêtre l'espace de tous les disques de votre ordinateur et de tous les partages de votre réseau, trouvez ce qui les remplit et récupérez de la place.

*[Read in English](README.md)*

![Tous les disques et partages, avec leur espace libre](docs/screenshots/storage-fr.png)

Arpent est une application de bureau pour Linux et Windows. L'arpent est une ancienne mesure de surface ; arpenter, c'est mesurer un terrain.

## Fonctions

- **Une vue de tout le stockage.** Disques locaux, dossiers réseau montés et partages SMB, avec l'espace pris et l'espace libre. Deux partages d'un même disque comptent une fois.
- **Recherche des serveurs** (mDNS et WS-Discovery), ou ajout par nom ou adresse. Ni montage système ni droits d'administrateur : Arpent parle lui-même SMB 2 et 3.
- **Ce qui prend la place** : chaque dossier dessiné comme une armoire, où une étagère est aussi épaisse que son contenu est gros, plus gros fichiers, répartition par type. Les dossiers se parcourent un par un ou se déplient en arborescence. La dernière analyse reste disponible, même serveur éteint.
- **Gestion des fichiers** entre deux lieux quelconques : copier, déplacer, renommer, supprimer, créer un dossier.
- **Un dossier devient une archive**, sur le même disque : ZIP ou 7z. Arpent relit l'archive, la compare au dossier, puis demande s'il faut supprimer la source.

![Un dossier en armoire, à côté de l'arborescence](docs/screenshots/cabinet-fr.png)

## Protection des fichiers

- Aucun remplacement sans choix : passer, garder les deux ou remplacer.
- Un fichier s'écrit sous un nom provisoire et prend son vrai nom une fois complet.
- Un déplacement vers un autre disque supprime la source après contrôle de la copie.
- La source d'une archive se supprime seulement si l'archive contient tout et si rien n'a changé depuis. Au moindre écart, rien n'est supprimé.
- Les liens symboliques ne sont jamais suivis.
- Sur un disque local, les éléments supprimés vont à la corbeille. **Un partage réseau n'a pas de corbeille, une clé USB sous Windows non plus : la suppression y est définitive.** La fenêtre le rappelle à chaque fois.

## Mots de passe

Ils vont dans le trousseau du système : Gestionnaire d'identifiants sous Windows, Secret Service (GNOME Keyring, KWallet, KeePassXC) sous Linux. Sans trousseau, Arpent les garde en mémoire jusqu'à sa fermeture. Un mot de passe mémorisé est envoyé seulement à l'adresse pour laquelle il a été saisi ; Arpent s'en sert pour se reconnecter à chaque démarrage. Arpent n'envoie aucune donnée à qui que ce soit.

## Installation

Les installateurs sont sur la [page des versions](https://github.com/Omniatek-fr/arpent/releases).

| Système | Fichier |
|---|---|
| Debian 12, Ubuntu 22.04, Mint 21 ou plus récent | `.deb` |
| Autres distributions Linux | `.AppImage` |
| Windows 10 et 11 | `-setup.exe` |

L'installateur Windows n'est pas signé : SmartScreen affiche un avertissement au premier lancement.

## Limites

- SMB 1, Kerberos et les liens DFS ne sont pas pris en charge.
- Compresser un dossier d'un partage fait passer les données par votre ordinateur. L'exécution sur le serveur, par SSH, est prévue.
- Vidéos, photos et archives existantes se compressent très peu. La fenêtre l'indique avant de commencer.
- Un serveur Samba qui suit les liens symboliques les cache à ses clients. Arpent reconnaît les dossiers liés avant de supprimer, déplacer ou archiver, et n'y touche pas. Si un lien mène à un dossier voisin (`latest` vers `2026-12`), rien n'indique lequel des deux est le lien : Arpent ne touche à aucun des deux, mais si vous ouvrez l'un d'eux et supprimez son contenu, vous supprimez les vrais fichiers. Les fichiers liés ne sont pas reconnaissables.
- Samba montre les noms que Windows n'accepte pas (`Alien: 2.mkv`) sous un alias court (`ATGFNN~Y.MKV`). Arpent peut renommer ou supprimer ces éléments et les déplacer dans le partage, mais il ne les copie pas et ne les archive pas, car leur vrai nom serait perdu.

## Licence

[MIT](LICENSE). Le nom et le logo d'Omniatek ne sont pas couverts par cette licence. Les licences des composants sont dans [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
