//! Network shares (SMB 2 and 3), without any help from the system.
//!
//! Known limit: a Samba server follows symbolic links by itself and shows their target.
//! Nothing in the protocol tells such a link from a real folder or file.
mod error;
mod link;
mod stream;

use crate::{Entry, EntryKind, Error, ErrorCode, ReadStream, RelPath, Result, Space, Volume, WriteStream};
use ::smb::{
    CreateDisposition, CreateOptions, Directory, FileAccessMask, FileAttributeTagInformation, FileAttributes,
    FileBasicInformation, FileCreateArgs, FileFsFullSizeInformation, FileIdBothDirectoryInformation, FileIdInformation,
    FileInternalInformation, FileNetworkOpenInformation, FileRenameInformation, ReparseTag, Resource, ResourceHandle,
    ShareAccessFlags, Tree,
    binrw_util::prelude::FileTime,
    rpc::{
        interface::{ShareKind, SrvSvc},
        ndr::NdrSyntaxes,
    },
};
use error::{CANNOT_DELETE, DEFERRED, from_smb, status};
use futures_util::StreamExt;
use link::{Dialer, Link, REQUEST_LIMIT, request, start};
use std::{fmt, sync::Arc, time::Duration};
use tokio::time::{Instant, sleep, timeout};
use zeroize::Zeroizing;

const LIST_BUFFER: u32 = 256 << 10;

/// `username` may be `name`, `DOMAIN\name` or `name@domain`. The password is wiped from
/// memory when this is dropped, and never printed.
#[derive(Clone)]
pub struct SmbCredentials {
    pub username: String,
    password: Zeroizing<String>,
}

impl fmt::Debug for SmbCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmbCredentials").field("username", &self.username).field("password", &"***").finish()
    }
}

#[derive(Debug, Clone)]
pub enum SmbLogin {
    Guest,
    User(SmbCredentials),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareInfo {
    pub name: String,
    pub comment: String,
    /// The name ends with `$`: administrative shares, and those hidden on purpose.
    pub hidden: bool,
}

/// A connected server. Clones share the connection.
#[derive(Clone)]
pub struct SmbServer(Arc<Dialer>);

impl SmbServer {
    /// `host`: a name, an IPv4 or an IPv6 address (with or without brackets).
    pub fn connect(host: &str, port: Option<u16>, login: SmbLogin) -> Result<SmbServer> {
        let host = host.trim();
        let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
        if host.is_empty() || host.contains(['/', '\\', '\0']) {
            return Err(Error::new(ErrorCode::InvalidName, format!("{host:?} is not a server name")));
        }
        let server = SmbServer(Arc::new(Dialer::new(host.to_owned(), port.unwrap_or(445), login)));
        let dialer = server.0.clone();
        start(async move { dialer.link().await.map(drop) })?.wait().map_err(|e| e.at(host))?;
        Ok(server)
    }

    /// The disk shares; printers and pipes are left out.
    pub fn shares(&self) -> Result<Vec<ShareInfo>> {
        let dialer = self.0.clone();
        let host = self.0.host.clone();
        let list = start(async move {
            dialer
                .on_share("IPC$", true, |_, tree| {
                    let host = host.clone();
                    async move { list_shares(&tree, &host).await }
                })
                .await
        })?;
        list.wait().map_err(|e| e.at(&self.0.host))
    }

    /// Opens a share, which checks that it exists and that the user may enter.
    pub fn volume(&self, share: &str) -> Result<SmbVolume> {
        let volume = SmbVolume { server: self.clone(), share: share.into() };
        volume.look(|_, _| async { Ok(()) }).map_err(|e| e.at(share))?;
        Ok(volume)
    }
}

async fn list_shares(tree: &Tree, host: &str) -> Result<Vec<ShareInfo>> {
    let Resource::Pipe(pipe) = open(tree, "srvsvc", &FileCreateArgs::make_pipe()).await? else {
        return Err(Error::new(ErrorCode::Io, "unexpected answer to the share list request"));
    };
    let mut service: SrvSvc<_> = request(pipe.bind(NdrSyntaxes::all())).await?;
    let all = request(async { Ok(service.netr_share_enum(host).await?) }).await?;
    let text = |s: Option<&_>| s.map(ToString::to_string).unwrap_or_default();
    Ok(all
        .iter()
        .filter(|s| s.share_type.kind() == ShareKind::Disk)
        .map(|s| {
            let name = text(s.netname.as_ref());
            ShareInfo { hidden: name.ends_with('$'), name, comment: text(s.remark.as_ref()) }
        })
        .collect())
}

/// A share of a server.
pub struct SmbVolume {
    server: SmbServer,
    share: Arc<str>,
}

impl SmbVolume {
    /// Runs a request that changes nothing: it is sent again if the connection was lost.
    fn look<T, W, F>(&self, work: W) -> Result<T>
    where
        T: Send + 'static,
        W: Fn(Arc<Link>, Arc<Tree>) -> F + Send + Sync + 'static,
        F: Future<Output = Result<T>> + Send,
    {
        self.run(true, work)
    }

    fn run<T, W, F>(&self, again: bool, work: W) -> Result<T>
    where
        T: Send + 'static,
        W: Fn(Arc<Link>, Arc<Tree>) -> F + Send + Sync + 'static,
        F: Future<Output = Result<T>> + Send,
    {
        let (dialer, share) = (self.server.0.clone(), self.share.clone());
        start(async move { dialer.on_share(&share, again, work).await })?.wait()
    }

    /// The disk behind the share. Two volumes with the same value are on the same disk. Two
    /// different values prove nothing: a Btrfs subvolume or a ZFS dataset has its own, so
    /// compare the total and free sizes too. `None` if the server does not tell, which is the
    /// case of older versions of Samba (4.15 for instance).
    ///
    /// The serial number of FileFsVolumeInformation cannot be used: Samba makes it from the
    /// name of the share. FileIdInformation gives the serial number on Windows, and the device
    /// number with the versions of Samba that know it.
    pub fn volume_identity(&self) -> Option<String> {
        let serial = self.look(|_, tree| async move {
            let root = open(&tree, "", &existing(read_attributes())).await?;
            let id = request(opened(&root).query_info::<FileIdInformation>()).await?;
            close(&root).await?;
            Ok(id.volume_serial_number)
        });
        let serial = serial.ok().filter(|s| *s != 0)?;
        Some(format!("{}/{serial:x}", self.server.0.host.to_lowercase()))
    }

    fn remove(&self, path: &RelPath, dir: bool) -> Result<()> {
        if path.is_root() {
            return Err(Error::new(ErrorCode::Unsupported, "the root cannot be removed"));
        }
        let wire = wire(path)?;
        self.run(false, move |_, tree| {
            let wire = wire.clone();
            async move { remove(&tree, &wire, dir).await }
        })
        .map_err(|e| e.at(path))
    }
}

impl Volume for SmbVolume {
    fn space(&self) -> Result<Space> {
        self.look(|_, tree| async move {
            let root = open(&tree, "", &existing(read_attributes())).await?;
            let s = request(opened(&root).query_fs_info::<FileFsFullSizeInformation>()).await?;
            close(&root).await?;
            let unit = u64::from(s.sectors_per_allocation_unit) * u64::from(s.bytes_per_sector);
            Ok(Space {
                total: s.total_allocation_units.saturating_mul(unit),
                free: s.caller_available_allocation_units.saturating_mul(unit),
            })
        })
        .map_err(|e| e.at(&self.share))
    }

    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        let wire = wire(dir)?;
        self.look(move |_, tree| {
            let wire = wire.clone();
            async move { Ok(list(&tree, &wire).await?.entries) }
        })
        .map_err(|e| e.at(dir))
    }

    fn list_own(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        let Some(parent) = dir.parent() else { return self.list(dir) };
        let (wire, parent) = (wire(dir)?, wire(&parent)?);
        self.look(move |_, tree| {
            let (wire, parent) = (wire.clone(), parent.clone());
            async move {
                let listing = list(&tree, &wire).await?;
                // Samba follows links by itself. What betrays them is `..`: seen from the
                // target of a link, it is not the folder that holds the link.
                if let (Some(own), Some(up)) = (listing.id, listing.parent_id)
                    && id_of(&tree, &wire).await? == own
                    && id_of(&tree, &parent).await? != up
                {
                    return Err(Error::new(ErrorCode::Unsupported, "a link to another folder, followed by the server"));
                }
                Ok(listing.entries)
            }
        })
        .map_err(|e| e.at(dir))
    }

    fn stat(&self, path: &RelPath) -> Result<Entry> {
        let wire = wire(path)?;
        let name = path.file_name().unwrap_or_default().to_owned();
        self.look(move |_, tree| {
            let (wire, name) = (wire.clone(), name.clone());
            async move { stat(&tree, &wire, name).await }
        })
        .map_err(|e| e.at(path))
    }

    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>> {
        let wire = wire(file)?;
        let access = read_attributes().with_file_read_data(true);
        // Without the "open the link itself" option, the server refuses a link.
        let args = existing(access).with_options(CreateOptions::new().with_non_directory_file(true));
        let reader = self.look(move |link, tree| {
            let (wire, args) = (wire.clone(), args.clone());
            async move {
                match open(&tree, &wire, &args).await? {
                    Resource::File(f) => Ok(stream::Reader::new(f, link)),
                    _ => Err(Error::new(ErrorCode::Unsupported, "not a regular file")),
                }
            }
        });
        Ok(Box::new(reader.map_err(|e| e.at(file))?))
    }

    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>> {
        let wire = wire(file)?;
        let access = read_attributes()
            .with_file_write_attributes(true)
            .with_file_write_data(true)
            .with_file_append_data(true)
            .with_synchronize(true);
        let args = FileCreateArgs::default()
            .with_disposition(CreateDisposition::Create)
            .with_attributes(FileAttributes::new().with_normal(true))
            .with_options(CreateOptions::new().with_non_directory_file(true))
            .with_desired_access(access)
            .with_share_access(ShareAccessFlags::new().with_read(true).with_delete(true));
        let writer = self.run(false, move |link, tree| {
            let (wire, args) = (wire.clone(), args.clone());
            async move {
                match open(&tree, &wire, &args).await? {
                    Resource::File(f) => Ok(stream::Writer::new(f, link)),
                    _ => Err(Error::new(ErrorCode::Unsupported, "not a regular file")),
                }
            }
        });
        Ok(Box::new(writer.map_err(|e| e.at(file))?))
    }

    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        let wire = wire(dir)?;
        let args = FileCreateArgs::default()
            .with_disposition(CreateDisposition::Create)
            .with_attributes(FileAttributes::new().with_directory(true))
            .with_options(CreateOptions::new().with_directory_file(true))
            .with_desired_access(read_attributes().with_synchronize(true));
        self.run(false, move |_, tree| {
            let (wire, args) = (wire.clone(), args.clone());
            async move { close(&open(&tree, &wire, &args).await?).await }
        })
        .map_err(|e| e.at(dir))
    }

    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        if from.is_root() || to.is_root() {
            return Err(Error::new(ErrorCode::Unsupported, "the root cannot be renamed"));
        }
        let (old, new) = (wire(from)?, wire(to)?);
        let paths = Arc::new((from.clone(), to.clone()));
        self.run(false, move |_, tree| {
            let (old, new, paths) = (old.clone(), new.clone(), paths.clone());
            async move {
                let access = read_attributes().with_delete(true).with_synchronize(true);
                let item = open(&tree, &old, &existing(access)).await.map_err(|e| e.at(&paths.0))?;
                let info = FileRenameInformation {
                    replace_if_exists: false.into(),
                    root_directory: 0,
                    file_name: new.as_str().into(),
                };
                match request(opened(&item).set_info(info)).await {
                    Err(e) if e.detail == DEFERRED => {
                        close(&item).await?;
                        until_gone(&tree, &old).await
                    }
                    Err(e) => Err(e.at(&paths.1)),
                    Ok(()) => close(&item).await,
                }
            }
        })
        .map_err(|e| e.at(from))
    }

    fn remove_file(&self, file: &RelPath) -> Result<()> {
        self.remove(file, false)
    }

    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        self.remove(dir, true)
    }

    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        let wire = wire(path)?;
        // 0 means "do not change" in the protocol.
        let time = unix_ms.saturating_add(UNIX_EPOCH_MS).saturating_mul(10_000).max(1) as u64;
        self.run(false, move |_, tree| {
            let wire = wire.clone();
            async move {
                let item =
                    open(&tree, &wire, &existing(FileAccessMask::new().with_file_write_attributes(true))).await?;
                request(opened(&item).set_info(basic(time.into(), FileAttributes::new()))).await?;
                close(&item).await
            }
        })
        .map_err(|e| e.at(path))
    }

    fn windows_names(&self) -> bool {
        true
    }
}

/// Milliseconds between 1601, where SMB times start, and 1970.
const UNIX_EPOCH_MS: i64 = 11_644_473_600_000;

/// The path as the server wants it. A `\` or a `:` inside a name would change its meaning:
/// another folder, or a hidden stream of the file.
fn wire(path: &RelPath) -> Result<String> {
    if path.as_str().contains(['\\', ':']) {
        return Err(Error::new(ErrorCode::InvalidName, "\\ and : are not allowed on a network share").at(path));
    }
    Ok(path.as_str().replace('/', "\\"))
}

fn read_attributes() -> FileAccessMask {
    FileAccessMask::new().with_file_read_attributes(true)
}

/// Opens what bears the name, be it a link, and disturbs nobody.
fn existing(access: FileAccessMask) -> FileCreateArgs {
    FileCreateArgs::default()
        .with_disposition(CreateDisposition::Open)
        .with_desired_access(access)
        .with_options(CreateOptions::new().with_open_reparse_point(true))
}

fn basic(modified: FileTime, attributes: FileAttributes) -> FileBasicInformation {
    FileBasicInformation {
        creation_time: FileTime::ZERO,
        last_access_time: FileTime::ZERO,
        last_write_time: modified,
        change_time: FileTime::ZERO,
        file_attributes: attributes,
    }
}

async fn open(tree: &Tree, path: &str, args: &FileCreateArgs) -> Result<Resource> {
    request(tree.create(path, args)).await
}

fn opened(r: &Resource) -> &ResourceHandle {
    match r {
        Resource::File(f) => f.handle(),
        Resource::Directory(d) => &d.handle,
        Resource::Pipe(p) => p.handle(),
    }
}

/// After an error, dropping the resource closes it too, in the background.
async fn close(r: &Resource) -> Result<()> {
    match request(opened(r).close()).await {
        Err(e) if e.detail == DEFERRED => Ok(()),
        r => r,
    }
}

struct Listing {
    entries: Vec<Entry>,
    /// Identifiers of the folder and of the one above, when the server tells them.
    id: Option<u64>,
    parent_id: Option<u64>,
}

async fn id_of(tree: &Tree, path: &str) -> Result<u64> {
    let item = open(tree, path, &existing(read_attributes())).await?;
    let info = request(opened(&item).query_info::<FileInternalInformation>()).await?;
    close(&item).await?;
    Ok(info.index_number)
}

async fn list(tree: &Tree, path: &str) -> Result<Listing> {
    let access = FileAccessMask::new().with_file_read_data(true).with_synchronize(true);
    let args =
        existing(access).with_options(CreateOptions::new().with_directory_file(true).with_open_reparse_point(true));
    let Resource::Directory(dir) = open(tree, path, &args).await? else {
        return Err(Error::new(ErrorCode::Unsupported, "is not a folder"));
    };
    let dir = Arc::new(dir);
    let mut entries = Vec::new();
    let (mut id, mut parent_id) = (None, None);
    {
        let mut found =
            request(Directory::query_with_options::<FileIdBothDirectoryInformation>(&dir, "*", LIST_BUFFER)).await?;
        while let Some(item) = request(async { found.next().await.transpose() }).await? {
            let name = String::from_utf16_lossy(&item.file_name);
            if name == "." || name == ".." {
                let told = Some(item.file_id).filter(|id| *id != 0 && *id != u64::MAX);
                *(if name == "." { &mut id } else { &mut parent_id }) = told;
                continue;
            }
            let addressable = String::from_utf16(&item.file_name).is_ok()
                && RelPath::root().join(&name).is_ok_and(|p| wire(&p).is_ok());
            let kind = kind(item.file_attributes, item.reparse_tag.map(|t| t as u32));
            entries.push(Entry {
                addressable,
                ..entry(name, kind, item.file_attributes, item.end_of_file, item.last_write_time)
            });
        }
    }
    request(dir.close()).await.or_else(|e| if e.detail == DEFERRED { Ok(()) } else { Err(e) })?;
    Ok(Listing { entries, id, parent_id })
}

async fn stat(tree: &Tree, path: &str, name: String) -> Result<Entry> {
    let item = open(tree, path, &existing(read_attributes())).await?;
    let info = request(opened(&item).query_info::<FileNetworkOpenInformation>()).await?;
    let tag = if info.file_attributes.reparse_point() { Some(tag(&item).await?) } else { None };
    close(&item).await?;
    Ok(entry(name, kind(info.file_attributes, tag), info.file_attributes, info.end_of_file, info.last_write_time))
}

async fn tag(item: &Resource) -> Result<u32> {
    Ok(request(opened(item).query_info::<FileAttributeTagInformation>()).await?.reparse_tag as u32)
}

fn kind(attributes: FileAttributes, tag: Option<u32>) -> EntryKind {
    use ReparseTag as T;
    // Other reparse points (deduplication, compression, cloud) are real files and folders.
    const NAME_SURROGATE: u32 = 0x2000_0000;
    let is = |tags: &[u32]| tag.is_some_and(|t| tags.contains(&t));
    if is(&[T::AfUnix as u32, T::LxFifo as u32, T::LxChr as u32, T::LxBlk as u32]) {
        EntryKind::Other
    } else if is(&[T::ReservedZero as u32, T::NFS as u32, T::Appexeclink as u32])
        || tag.is_some_and(|t| t & NAME_SURROGATE != 0)
    {
        EntryKind::Symlink
    } else if attributes.directory() {
        EntryKind::Dir
    } else {
        EntryKind::File
    }
}

fn entry(name: String, kind: EntryKind, attributes: FileAttributes, size: u64, modified: FileTime) -> Entry {
    let size = if kind == EntryKind::File { size } else { 0 };
    Entry {
        hidden: attributes.hidden() || name.starts_with('.'),
        name,
        kind,
        size,
        // Samba rounds the allocated size up to 1 MiB: it says nothing useful.
        on_disk: size,
        modified: (!modified.is_zero()).then(|| (*modified / 10_000) as i64 - UNIX_EPOCH_MS),
        addressable: true,
        hard_link: None,
    }
}

async fn remove(tree: &Tree, path: &str, dir: bool) -> Result<()> {
    let options = CreateOptions::new().with_open_reparse_point(true).with_directory_file(dir);
    let args = existing(read_attributes().with_delete(true)).with_options(options);
    let item = open(tree, path, &args).await?;
    if !dir && item.is_dir() {
        // A link to a folder is removed like a file, a folder is not.
        let info = request(opened(&item).query_info::<FileNetworkOpenInformation>()).await?;
        let tag = if info.file_attributes.reparse_point() { Some(tag(&item).await?) } else { None };
        if kind(info.file_attributes, tag) == EntryKind::Dir {
            return Err(Error::new(ErrorCode::Unsupported, "is a folder"));
        }
    }
    let mut marked = mark(&item).await?;
    if marked == Err(CANNOT_DELETE) {
        // The read-only attribute forbids the deletion, and the user asked for it.
        let info = request(opened(&item).query_info::<FileNetworkOpenInformation>()).await?;
        if info.file_attributes.readonly() {
            let other = open(tree, path, &existing(read_attributes().with_file_write_attributes(true))).await?;
            let cleared = FileAttributes::new().with_directory(dir).with_normal(!dir);
            request(opened(&other).set_info(basic(FileTime::ZERO, cleared))).await?;
            marked = mark(&item).await?;
            if marked.is_err() {
                request(opened(&other).set_info(basic(FileTime::ZERO, info.file_attributes))).await?;
            }
            close(&other).await?;
        }
    }
    let deferred = match marked {
        Ok(deferred) => deferred,
        Err(s) => return Err(error::from_status(s)),
    };
    // The deletion takes place here, and the server may still refuse it.
    close(&item).await?;
    if deferred { until_gone(tree, path).await } else { Ok(()) }
}

/// `Ok(Ok(true))`: the server postponed its answer. `Ok(Err(status))`: it refused.
async fn mark(item: &Resource) -> Result<std::result::Result<bool, u32>> {
    let marked = timeout(REQUEST_LIMIT, opened(item).mark_for_deletion()).await;
    let Ok(marked) = marked else {
        return Err(Error::new(ErrorCode::Unreachable, "no answer to a deletion"));
    };
    match marked {
        Ok(()) => Ok(Ok(false)),
        Err(e) => match status(&e) {
            Some(s) => Ok(Err(s)),
            None => match from_smb(e) {
                e if e.detail == DEFERRED => Ok(Ok(true)),
                e => Err(e),
            },
        },
    }
}

/// The answer to a deletion or a renaming was postponed, typically while another computer
/// lets go of the file. Its result is only visible in the folder.
async fn until_gone(tree: &Tree, path: &str) -> Result<()> {
    let start = Instant::now();
    while start.elapsed() < REQUEST_LIMIT {
        match open(tree, path, &existing(read_attributes())).await {
            Err(e) if e.code == ErrorCode::NotFound => return Ok(()),
            Ok(item) => close(&item).await?,
            Err(e) if e.code == ErrorCode::Unreachable => return Err(e),
            Err(_) => {}
        }
        sleep(Duration::from_millis(250)).await;
    }
    Err(Error::new(ErrorCode::AccessDenied, "in use elsewhere: the server did not confirm the operation"))
}
