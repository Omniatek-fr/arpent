use crate::{Error, ErrorCode, RelPath, Space};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io,
    ops::Deref,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_BACKUP_SEMANTICS,
    GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetFileInformationByHandle, INVALID_FILE_SIZE, MOVEFILE_WRITE_THROUGH,
    MoveFileExW,
};

/// The path of an item whose folders were checked. Unlike on Linux, a folder replaced by a
/// link between the check and the use is not noticed.
pub struct Place(PathBuf);

impl From<PathBuf> for Place {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Deref for Place {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Place {
    pub fn of_folder(root: &Path, dir: &RelPath) -> io::Result<Self> {
        let mut path = root.to_owned();
        for name in dir.components() {
            path.push(name);
            // Links and junctions. OneDrive and deduplicated folders are also reparse points,
            // but the standard library does not take them for links.
            if fs::symlink_metadata(&path)?.is_symlink() {
                return Err(Error::new(ErrorCode::Unsupported, format!("{name:?} is now a link")).into());
            }
        }
        Ok(Self(path))
    }

    pub fn join(mut self, name: &str) -> Self {
        self.0.push(name);
        self
    }
}

/// NUL-terminated, and in the `\\?\` form when it is too long for the usual one. The
/// standard library does this for its own calls, with the same limit (the one of a folder).
fn wide(p: &Path) -> io::Result<Vec<u16>> {
    const LIMIT: usize = 248;
    let raw = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let path = raw(p);
    if path.len() < LIMIT || path.starts_with(&text(r"\\?\")) {
        return Ok(path);
    }
    // The verbatim form accepts neither `/` nor `..`.
    let path = raw(&std::path::absolute(p)?);
    Ok(match path.strip_prefix(text(r"\\").as_slice()) {
        Some(share) => [&text(r"\\?\UNC\"), share].concat(),
        None => [text(r"\\?\"), path].concat(),
    })
}

pub fn space(p: &Path) -> io::Result<Space> {
    let path = wide(p)?;
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the path is NUL-terminated and the pointers are valid for the call.
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(Space { total, free }) }
}

/// Windows allows a change of case by itself.
pub fn rename_no_replace(from: &Path, to: &Path, _same_but_case: bool) -> io::Result<()> {
    let (from, to) = (wide(from)?, wide(to)?);
    // Without MOVEFILE_REPLACE_EXISTING, an existing target is an error.
    // SAFETY: both paths are NUL-terminated.
    let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The caller just checked that it is a file. FILE_FLAG_OPEN_REPARSE_POINT would not do: a
/// OneDrive file would then not be downloaded.
pub fn open_no_follow(p: &Path) -> io::Result<File> {
    File::open(p)
}

pub fn open_for_times(p: &Path) -> io::Result<File> {
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)
}

pub fn is_hidden(_: &str, m: &Metadata) -> bool {
    m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

pub fn on_disk(m: &Metadata, path: impl FnOnce() -> PathBuf) -> u64 {
    let is = |attributes| m.file_attributes() & attributes != 0;
    // Only in the cloud (OneDrive).
    if is(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_OFFLINE) {
        return 0;
    }
    if is(FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED) {
        return allocated(&path()).unwrap_or(m.len());
    }
    m.len()
}

fn allocated(p: &Path) -> io::Result<u64> {
    let path = wide(p)?;
    let mut high = 0u32;
    // SAFETY: the path is NUL-terminated and the pointer is valid for the call.
    let low = unsafe { GetCompressedFileSizeW(path.as_ptr(), &mut high) };
    // This value is also the low part of some sizes: only the error number tells.
    let error = io::Error::last_os_error();
    if low == INVALID_FILE_SIZE && error.raw_os_error() != Some(0) {
        return Err(error);
    }
    Ok(u64::from(high) << 32 | u64::from(low))
}

pub fn hard_link(_: &Metadata) -> Option<(u64, u64)> {
    None
}

pub fn identity(p: &Path) -> io::Result<Option<u64>> {
    // No access right is needed, and a file that is only in the cloud is not downloaded.
    let file = OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)?;
    // SAFETY: a plain structure of integers.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open and the pointer is valid for the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let number = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    // Some network drives do not know.
    Ok(Some(number).filter(|n| *n != 0 && *n != u64::MAX))
}

/// Nothing to do: opening a file always asks the server.
pub fn look_again(_: &Path) -> io::Result<()> {
    Ok(())
}

pub fn can_trash(_: &Path) -> io::Result<bool> {
    Ok(true)
}

pub fn trash_error(e: trash::Error) -> Error {
    // COPYENGINE_E_RECYCLE_*, only published in the much larger Shell feature: no Recycle Bin
    // on this drive, item too large for it, path too long for it, bin not found.
    const REFUSED: [u32; 4] = [0x8027_0036, 0x8027_0037, 0x8027_0038, 0x8027_003A];
    let refused = matches!(&e, trash::Error::Os { code, .. } if REFUSED.contains(&(*code as u32)));
    Error::new(if refused { ErrorCode::NoTrash } else { ErrorCode::Io }, e.to_string())
}
