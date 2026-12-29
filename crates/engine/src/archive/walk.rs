use crate::{EntryKind, Error, ErrorCode, RelPath, Result, Skipped, Task, Volume};

pub(super) struct Tree {
    pub files: Vec<FileItem>,
    /// With their modification time. The root first, every folder before what it contains.
    pub folders: Vec<(RelPath, Option<i64>)>,
    /// What is in the folder but cannot be archived.
    pub skipped: Vec<Skipped>,
}

pub(super) struct FileItem {
    pub path: RelPath,
    /// As listed. The size that counts is the one seen when the file is read.
    pub size: u64,
}

const ALIAS: &str = "the server hides the real name, which would be lost";

/// Lists everything under `dir`, without following links.
pub(super) fn walk(vol: &dyn Volume, dir: &RelPath, task: &Task) -> Result<Tree> {
    if dir.file_name().is_some_and(|name| vol.is_alias(name)) {
        return Err(Error::new(ErrorCode::InvalidName, ALIAS).at(dir));
    }
    let mut tree = Tree { files: Vec::new(), folders: Vec::new(), skipped: Vec::new() };
    let mut todo = vec![(dir.clone(), vol.stat(dir)?.modified)];
    while let Some((folder, modified)) = todo.pop() {
        task.check()?;
        task.set_current(folder.as_str());
        let mut entries = match vol.list_own(&folder) {
            Ok(entries) => entries,
            Err(e) if folder == *dir || is_fatal(&e) => return Err(e),
            Err(e) => {
                tree.skipped.push(Skipped { path: folder.to_string(), reason: e });
                continue;
            }
        };
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let first_subfolder = todo.len();
        for entry in entries {
            let mut skip = |code, why: &str| {
                let path = format!("{folder}/{}", entry.name);
                tree.skipped.push(Skipped { reason: Error::new(code, why).at(&path), path });
            };
            if !entry.addressable {
                skip(ErrorCode::InvalidName, "the name is not valid Unicode");
                continue;
            }
            if vol.is_alias(&entry.name) {
                skip(ErrorCode::InvalidName, ALIAS);
                continue;
            }
            let Ok(path) = folder.join(&entry.name) else {
                skip(ErrorCode::InvalidName, "the name cannot be used");
                continue;
            };
            match entry.kind {
                EntryKind::File => tree.files.push(FileItem { path, size: entry.size }),
                EntryKind::Dir => todo.push((path, entry.modified)),
                EntryKind::Symlink => skip(ErrorCode::Unsupported, "symbolic link"),
                EntryKind::Other => skip(ErrorCode::Unsupported, "special file"),
            }
        }
        todo[first_subfolder..].reverse();
        tree.folders.push((folder, modified));
    }
    Ok(tree)
}

/// Errors that are not about one file: going on would only repeat them.
pub(super) fn is_fatal(e: &Error) -> bool {
    matches!(
        e.code,
        ErrorCode::Cancelled | ErrorCode::Unreachable | ErrorCode::AuthRequired | ErrorCode::BadCredentials
    )
}

fn extension(path: &RelPath) -> Option<String> {
    path.file_name()?.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase())
}

/// Types that compression does not make smaller. They are stored as they are.
pub(super) fn is_stored(path: &RelPath) -> bool {
    extension(path).is_some_and(|ext| {
        matches!(
            ext.as_str(),
            // Video. Not "ts", which is also TypeScript.
            "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "mpg" | "mpeg" | "vob" | "mts" | "m2ts"
            | "3gp" | "ogv"
            // Pictures
            | "jpg" | "jpeg" | "jfif" | "heic" | "heif" | "webp" | "avif" | "jxl" | "png" | "gif"
            // Sound
            | "mp3" | "aac" | "m4a" | "m4b" | "flac" | "ogg" | "oga" | "opus" | "wma" | "ape" | "ac3" | "dts" | "mka"
            // Archives and packages
            | "zip" | "7z" | "rar" | "gz" | "tgz" | "xz" | "txz" | "zst" | "tzst" | "bz2" | "tbz2" | "br" | "lz4"
            | "lzma" | "cab" | "apk" | "jar" | "deb" | "rpm"
            // Documents that are ZIP files
            | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub"
        )
    })
}

/// Same, for the forecast. PDF files are mostly compressed inside, but not always: they
/// count as compressed, and compression is still tried.
pub(super) fn is_compressed(path: &RelPath) -> bool {
    is_stored(path) || extension(path).as_deref() == Some("pdf")
}
