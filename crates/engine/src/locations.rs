//! Disks of this machine, and network folders mounted by the system.
use crate::{Error, ErrorCode, Location, LocationKind, Result, Space, Volume, fs::local::LocalVolume};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const ID_PREFIX: &str = "local:";

/// How long a mount may take to answer before it is shown without its space.
const PROBE_LIMIT: Duration = Duration::from_secs(2);

/// Disks and network mounts, sorted by address. Returns within about two seconds even
/// if a mounted server is dead.
pub fn local_locations() -> Vec<Location> {
    let mut mounts = sys::mounts();
    mounts.sort_by(|a, b| a.address.cmp(&b.address));
    // All probes start before the first wait: several dead mounts cost the limit once.
    let probes: Vec<_> = mounts.iter().map(|m| Probe::start(&m.address)).collect();
    mounts.into_iter().zip(probes).filter_map(|(m, probe)| sys::complete(m, probe.and_then(|p| p.wait()))).collect()
}

/// Opens a location returned by [`local_locations`], and nothing else.
pub fn open_local(id: &str) -> Result<LocalVolume> {
    sys::mounts()
        .into_iter()
        .find(|m| m.id == id)
        .map(|m| LocalVolume::new(m.address).with_trash(m.trash))
        .ok_or_else(|| Error::new(ErrorCode::NotFound, "this disk is not connected").at(id))
}

/// A network mount can have a hidden trash folder that nobody empties, or none at all, and
/// Windows has no Recycle Bin on a USB stick.
fn has_trash(kind: LocationKind) -> bool {
    match kind {
        LocationKind::Fixed => true,
        LocationKind::Removable => !cfg!(windows),
        LocationKind::NetworkMount | LocationKind::Smb => false,
    }
}

fn location(kind: LocationKind, address: String, label: Option<String>) -> Location {
    Location {
        id: format!("{ID_PREFIX}{address}"),
        kind,
        label: label.unwrap_or_else(|| default_label(&address)),
        address,
        fs_type: None,
        space: None,
        space_group: None,
        read_only: false,
        trash: has_trash(kind),
    }
}

fn default_label(address: &str) -> String {
    if address == "/" {
        return "System".to_owned();
    }
    let trimmed = address.trim_end_matches(['/', '\\']);
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
}

/// What needs an answer from the disk or the server. A dead mount blocks the call for
/// ever, so it runs in its own thread, and a mount never has more than one.
struct Probe {
    started: Instant,
    /// Outer `None`: no answer yet.
    answer: Mutex<Option<Option<sys::Details>>>,
    ready: Condvar,
}

static RUNNING: Mutex<Option<HashMap<String, Arc<Probe>>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Probe {
    fn start(address: &str) -> Option<Arc<Self>> {
        let mut running = lock(&RUNNING);
        let running = running.get_or_insert_default();
        if let Some(p) = running.get(address) {
            return Some(p.clone());
        }
        let probe = Arc::new(Self { started: Instant::now(), answer: Mutex::new(None), ready: Condvar::new() });
        let (mine, address) = (probe.clone(), address.to_owned());
        let key = address.clone();
        std::thread::Builder::new()
            .name("mount-probe".into())
            .spawn(move || {
                let details = sys::details(&address);
                if let Some(r) = lock(&RUNNING).as_mut() {
                    r.remove(&address);
                }
                *lock(&mine.answer) = Some(details);
                mine.ready.notify_all();
            })
            .ok()?;
        running.insert(key, probe.clone());
        Some(probe)
    }

    fn wait(&self) -> Option<sys::Details> {
        let left = PROBE_LIMIT.saturating_sub(self.started.elapsed());
        let (answer, _) = self
            .ready
            .wait_timeout_while(lock(&self.answer), left, |a| a.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        answer.clone().flatten()
    }
}

fn space(address: &str) -> Option<Space> {
    LocalVolume::new(Path::new(address)).space().ok()
}

/// Every folder where a file system is mounted, and whether it is a network one.
#[cfg(unix)]
pub(crate) fn mount_points() -> Vec<(String, bool)> {
    let text = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    sys::parse(&text).into_iter().map(|m| (m.is_network(), m)).map(|(network, m)| (m.mount_point, network)).collect()
}

#[cfg(unix)]
mod sys {
    use super::*;
    use std::{collections::HashSet, fs, path::PathBuf};

    #[derive(Clone)]
    pub struct Details(Space);

    pub fn details(address: &str) -> Option<Details> {
        space(address).map(Details)
    }

    pub fn complete(mut m: Location, details: Option<Details>) -> Option<Location> {
        m.space = details.map(|d| d.0);
        Some(m)
    }

    pub fn mounts() -> Vec<Location> {
        let text = match fs::read("/proc/self/mountinfo") {
            Ok(t) => t,
            Err(e) => {
                log::warn!("cannot list the mounted disks: {e}");
                return Vec::new();
            }
        };
        let labels = volume_labels();
        // Containers mount single files (/etc/hosts) from the disk of the host.
        select(parse(&text), |p| fs::metadata(p).is_ok_and(|m| m.is_dir()))
            .into_iter()
            .map(|m| {
                let network = m.is_network();
                let label = fs::canonicalize(&m.source).ok().and_then(|d| labels.get(&d).cloned());
                let kind = match network {
                    true => LocationKind::NetworkMount,
                    false if is_removable(&m.device) => LocationKind::Removable,
                    false => LocationKind::Fixed,
                };
                let space_group = match m.fs_type.as_str() {
                    _ if network => format!("net:{}", m.source.to_lowercase()),
                    // Every dataset of a pool takes its space from the pool.
                    "zfs" => format!("zfs:{}", m.source.split('/').next().unwrap_or_default()),
                    _ => format!("dev:{}", m.device),
                };
                Location {
                    fs_type: Some(m.fs_type),
                    space_group: Some(space_group),
                    read_only: m.read_only,
                    ..location(kind, m.mount_point, label.filter(|_| !network))
                }
            })
            .collect()
    }

    #[derive(Debug)]
    pub struct Mount {
        /// `major:minor`
        device: String,
        /// Folder of the file system that is mounted: `/` unless it is a bind mount.
        root: String,
        pub mount_point: String,
        fs_type: String,
        source: String,
        read_only: bool,
    }

    impl Mount {
        pub fn is_network(&self) -> bool {
            matches!(
                self.fs_type.as_str(),
                "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "ncpfs" | "afs" | "ceph" | "glusterfs" | "9p" | "virtiofs"
            ) || self.fs_type.strip_prefix("fuse.").is_some_and(|f| {
                matches!(
                    f,
                    "sshfs" | "rclone" | "s3fs" | "davfs" | "davfs2" | "curlftpfs" | "smbnetfs" | "glusterfs" | "ceph"
                )
            })
        }

        fn is_disk(&self) -> bool {
            let image = matches!(self.fs_type.as_str(), "squashfs" | "erofs" | "overlay" | "devtmpfs" | "tmpfs");
            matches!(self.fs_type.as_str(), "zfs" | "btrfs" | "bcachefs" | "fuse.mergerfs")
                || (self.source.starts_with("/dev/") && !image)
        }

        fn is_internal(&self) -> bool {
            const INTERNAL: [&str; 7] =
                ["/boot", "/efi", "/snap", "/var/snap", "/var/lib/snapd", "/var/lib/docker", "/var/lib/containers"];
            INTERNAL.iter().any(|dir| Path::new(&self.mount_point).starts_with(dir))
        }
    }

    pub fn parse(mountinfo: &[u8]) -> Vec<Mount> {
        mountinfo.split(|b| *b == b'\n').filter_map(parse_line).collect()
    }

    /// `36 35 98:0 /root /mnt rw,noatime master:1 - ext3 /dev/root rw,errors=continue`
    fn parse_line(line: &[u8]) -> Option<Mount> {
        // A name that is not valid Unicode cannot be part of an id.
        let line = std::str::from_utf8(line).ok()?;
        let (mount, fs) = line.split_once(" - ")?;
        let mut mount = mount.split(' ').skip(2);
        let mut fs = fs.split(' ');
        let read_only = |options: &str| options.split(',').any(|o| o == "ro");
        let (device, root) = (mount.next()?.to_owned(), unescape(mount.next()?)?);
        let (mount_point, mount_options) = (unescape(mount.next()?)?, mount.next()?);
        Some(Mount {
            device,
            root,
            mount_point,
            fs_type: fs.next()?.to_owned(),
            source: unescape(fs.next()?)?,
            read_only: read_only(mount_options) || fs.next().is_some_and(read_only),
        })
    }

    /// The kernel writes spaces and a few other characters as `\040`.
    pub fn unescape(s: &str) -> Option<String> {
        let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
        while i < b.len() {
            let code = (b[i] == b'\\')
                .then(|| b.get(i + 1..i + 4))
                .flatten()
                .and_then(|d| std::str::from_utf8(d).ok())
                .and_then(|d| u8::from_str_radix(d, 8).ok());
            out.push(code.unwrap_or(b[i]));
            i += if code.is_some() { 4 } else { 1 };
        }
        String::from_utf8(out).ok()
    }

    /// Keeps what the user would call a disk or a network folder, each once.
    pub fn select(mounts: Vec<Mount>, is_dir: impl Fn(&str) -> bool) -> Vec<Mount> {
        // Only the last mount on a folder is visible.
        let mut visible: Vec<Mount> = Vec::new();
        let mut seen = HashSet::new();
        for m in mounts.into_iter().rev() {
            if seen.insert(m.mount_point.clone()) {
                visible.push(m);
            }
        }
        // `is_dir` is not asked for a network mount: it could block for ever.
        visible.retain(|m| m.is_network() || (m.is_disk() && !m.is_internal() && is_dir(&m.mount_point)));
        visible.sort_by_key(|m| m.mount_point.len());
        let mut devices = HashSet::new();
        visible.retain(|m| {
            // Two folders of one network share are two distinct places, and the first
            // one does not give access to the second one.
            let part = if m.is_network() { format!("{}\0{}", m.source, m.root) } else { String::new() };
            devices.insert((m.device.clone(), part))
        });
        visible
    }

    fn volume_labels() -> HashMap<PathBuf, String> {
        let Ok(dir) = fs::read_dir("/dev/disk/by-label") else { return HashMap::new() };
        dir.flatten()
            .filter_map(|e| Some((fs::canonicalize(e.path()).ok()?, udev_unescape(e.file_name().to_str()?)?)))
            .collect()
    }

    /// udev writes special characters as `\x20`.
    fn udev_unescape(s: &str) -> Option<String> {
        let mut parts = s.split("\\x");
        let mut out = parts.next()?.as_bytes().to_vec();
        for p in parts {
            out.push(u8::from_str_radix(p.get(..2)?, 16).ok()?);
            out.extend_from_slice(&p.as_bytes()[2..]);
        }
        String::from_utf8(out).ok()
    }

    /// USB disks declare themselves as fixed: the way they are plugged says more.
    fn is_removable(device: &str) -> bool {
        let Ok(dev) = fs::canonicalize(format!("/sys/dev/block/{device}")) else { return false };
        let flag = |p: &Path| fs::read_to_string(p.join("removable")).is_ok_and(|s| s.trim() == "1");
        dev.to_string_lossy().contains("/usb") || flag(&dev) || dev.parent().is_some_and(flag)
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use windows_sys::Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW},
        System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode},
    };

    // Values of GetDriveTypeW, only published in the much larger WindowsProgramming feature.
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;
    const DRIVE_RAMDISK: u32 = 6;
    const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;

    #[derive(Clone)]
    pub struct Details {
        space: Option<Space>,
        label: String,
        fs_type: String,
        serial: u32,
        read_only: bool,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn text(buf: &[u16]) -> String {
        String::from_utf16_lossy(buf.split(|c| *c == 0).next().unwrap_or_default())
    }

    pub fn mounts() -> Vec<Location> {
        // 26 drives of 4 characters and a final NUL.
        let mut buf = [0u16; 128];
        // SAFETY: the length given is the length of the buffer.
        let n = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
        buf.get(..n)
            .unwrap_or_default()
            .split(|c| *c == 0)
            .filter(|d| !d.is_empty())
            .filter_map(|d| {
                let address = String::from_utf16_lossy(d);
                // SAFETY: the path is NUL-terminated.
                let kind = match unsafe { GetDriveTypeW(wide(&address).as_ptr()) } {
                    DRIVE_FIXED | DRIVE_RAMDISK => LocationKind::Fixed,
                    DRIVE_REMOVABLE | DRIVE_CDROM => LocationKind::Removable,
                    DRIVE_REMOTE => LocationKind::NetworkMount,
                    _ => return None,
                };
                Some(location(kind, address, None))
            })
            .collect()
    }

    pub fn details(address: &str) -> Option<Details> {
        let (mut label, mut fs_type) = ([0u16; 261], [0u16; 261]);
        let (mut serial, mut flags) = (0u32, 0u32);
        // SAFETY: the path is NUL-terminated, the lengths are those of the buffers, and the
        // pointers left out are optional.
        let ok = unsafe {
            // Without this, an empty card reader opens a system message box.
            SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut());
            GetVolumeInformationW(
                wide(address).as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &mut serial,
                std::ptr::null_mut(),
                &mut flags,
                fs_type.as_mut_ptr(),
                fs_type.len() as u32,
            )
        };
        (ok != 0).then(|| Details {
            space: space(address),
            label: text(&label),
            fs_type: text(&fs_type),
            serial,
            read_only: flags & FILE_READ_ONLY_VOLUME != 0,
        })
    }

    pub fn complete(mut m: Location, details: Option<Details>) -> Option<Location> {
        let Some(d) = details else {
            // An empty drive is not a place.
            return (m.kind != LocationKind::Removable).then_some(m);
        };
        m.space = d.space;
        if !d.label.is_empty() {
            m.label = d.label;
        }
        m.fs_type = Some(d.fs_type).filter(|t| !t.is_empty());
        // Two drive letters of one volume have its serial number. Some servers send 0.
        m.space_group = Some(if d.serial != 0 { format!("vol:{:08x}", d.serial) } else { m.id.clone() });
        m.read_only = d.read_only;
        Some(m)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const MOUNTINFO: &[u8] = br"22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 0:21 / /proc rw,nosuid shared:2 - proc proc rw
24 22 0:5 / /dev rw,nosuid shared:3 - devtmpfs udev rw,size=16G
25 22 8:1 / /boot/efi rw,relatime shared:4 - vfat /dev/sda1 rw
26 22 7:3 / /snap/core22/1 ro,nodev shared:5 - squashfs /dev/loop3 ro
27 22 0:60 / /var/lib/docker/overlay2/abc/merged rw shared:6 - overlay overlay rw,lowerdir=/a
28 22 8:2 /srv/data /export/data rw,relatime shared:1 - ext4 /dev/sda2 rw
29 22 8:17 / /media/me/USB\040stick\134a ro,relatime shared:7 - exfat /dev/sdb1 rw
30 22 0:70 / /mnt/nas rw,relatime shared:8 - nfs4 nas:/volume1/media rw,vers=4.2
31 22 0:71 / /mnt/share rw,relatime - cifs //nas/share rw,vers=3.1.1
32 22 0:71 /sub /mnt/sub rw,relatime - cifs //nas/share rw,vers=3.1.1
33 22 0:72 / /home/me/remote rw - fuse.sshfs me@host:/srv rw
34 22 0:73 / /run/user/1000/doc rw - fuse.portal portal rw
35 22 8:33 / /mnt/disk rw - xfs /dev/sdc1 rw
36 35 8:49 / /mnt/disk rw - xfs /dev/sdd1 rw
garbage
";

    #[test]
    fn mountinfo_keeps_real_places_once() {
        let kept = sys::select(sys::parse(MOUNTINFO), |_| true);
        let mut points: Vec<_> = kept.iter().map(|m| m.mount_point.as_str()).collect();
        points.sort();
        assert_eq!(
            points,
            ["/", "/home/me/remote", "/media/me/USB stick\\a", "/mnt/disk", "/mnt/nas", "/mnt/share", "/mnt/sub"]
        );
    }

    #[test]
    fn opens_only_what_is_listed() {
        for l in local_locations() {
            assert_eq!(open_local(&l.id).unwrap().has_trash(), l.trash, "{}", l.id);
            assert_eq!(l.trash, l.kind != LocationKind::NetworkMount, "{}", l.id);
        }
        assert!(open_local("local:/proc").is_err());
        assert!(open_local("/").is_err());
    }
}
