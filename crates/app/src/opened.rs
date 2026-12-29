//! Files of the shares opened with the applications of the system: read-only copies in the
//! cache.
//!
//! A copy is `<date>-<size>/<name>` in the folder `open`, both in hexadecimal. Its date and
//! its size tell the next start that it is still this copy: some applications save in the
//! folder of the open document, and what the user wrote is never removed.
use crate::jobs::now_ms;
use arpent_engine::{
    Result, Task,
    path::check_new_name,
    scan::{Category, category_of},
};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Copies `from` into the folder `open`, and returns where.
pub fn copy(from: &mut dyn Read, open: &Path, name: &str, task: &Task) -> Result<PathBuf> {
    let date = now_ms() as u64;
    let part = open.join(format!("{date:x}.part"));
    let result = (|| {
        let mut size = 0;
        {
            let mut to = fs::File::create_new(&part)?;
            let mut block = vec![0; 1 << 20];
            loop {
                task.check()?;
                let n = from.read(&mut block)?;
                if n == 0 {
                    break;
                }
                to.write_all(&block[..n])?;
                size += n as u64;
                task.add_bytes(n as u64);
            }
            // Before the file is read-only.
            #[cfg(windows)]
            mark_as_foreign(&part);
            to.set_modified(date_of(date))?;
            // Changes would be lost: they do not go back to the share.
            let mut rights = to.metadata()?.permissions();
            rights.set_readonly(true);
            to.set_permissions(rights)?;
        }
        let folder = open.join(format!("{date:x}-{size:x}"));
        fs::create_dir(&folder)?;
        let copy = folder.join(local_name(name));
        fs::rename(&part, &copy)?;
        // "Save as" then proposes another folder.
        set_folder_writable(&folder, false)?;
        Ok(copy)
    })();
    if result.is_err() {
        let _ = remove_copy(&part);
    }
    result
}

/// Windows then opens it with the same care as a file from the network: no macros, protected
/// view.
#[cfg(windows)]
fn mark_as_foreign(file: &Path) {
    let mut stream = file.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    if let Err(e) = fs::write(&stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        log::warn!("the copy could not be marked as coming from the network: {e}");
    }
}

/// Removes the copies of the previous starts, and nothing else that is beside them.
pub fn clean(open: &Path) {
    let files = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    for path in files(open) {
        if path.extension().is_some_and(|e| e == "part") {
            let _ = remove_copy(&path);
            continue;
        }
        let Some((date, size)) = path.file_name().and_then(|n| n.to_str()).and_then(parse) else { continue };
        let _ = set_folder_writable(&path, true);
        for file in files(&path) {
            let is_copy = fs::symlink_metadata(&file).is_ok_and(|m| {
                m.is_file()
                    && m.permissions().readonly()
                    && m.len() == size
                    && m.modified().is_ok_and(|t| t == date_of(date))
            });
            if is_copy {
                let _ = remove_copy(&file);
            }
        }
        // Fails if anything is left.
        let _ = fs::remove_dir(&path);
    }
}

fn parse(folder: &str) -> Option<(u64, u64)> {
    let (date, size) = folder.split_once('-')?;
    Some((u64::from_str_radix(date, 16).ok()?, u64::from_str_radix(size, 16).ok()?))
}

fn date_of(ms: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(ms)
}

fn remove_copy(file: &Path) -> io::Result<()> {
    // Windows does not remove a read-only file.
    #[cfg(windows)]
    {
        let mut rights = fs::symlink_metadata(file)?.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        fs::set_permissions(file, rights)?;
    }
    fs::remove_file(file)
}

/// Without effect on Windows, where the attribute of a folder protects nothing.
#[cfg_attr(not(unix), allow(unused_variables))]
fn set_folder_writable(folder: &Path, writable: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(if writable { 0o700 } else { 0o500 }))?;
    }
    Ok(())
}

/// Files that the system would execute instead of showing.
pub fn may_run(name: &str) -> bool {
    const SCRIPTS: &[&str] = &[
        "exe",
        "com",
        "bat",
        "cmd",
        "ps1",
        "psm1",
        "vbs",
        "vbe",
        "js",
        "jse",
        "wsf",
        "wsh",
        "hta",
        "scr",
        "pif",
        "cpl",
        "msi",
        "msp",
        "msc",
        "reg",
        "lnk",
        "url",
        "jar",
        "sh",
        "bash",
        "zsh",
        "run",
        "desktop",
        "appimage",
        "py",
        "pyw",
        "pl",
        "rb",
        "chm",
        "scf",
        "inf",
        "application",
        "gadget",
        "website",
        "settingcontent-ms",
        "library-ms",
        "search-ms",
        "deb",
        "rpm",
        "flatpakref",
        "pyz",
        "pyzw",
        "pyc",
        "pyo",
        "jnlp",
        "appref-ms",
        "appinstaller",
        "xll",
        "wll",
        "rdp",
        "diagcab",
        "searchconnector-ms",
        "mst",
        "sct",
        "ws",
        "ppkg",
    ];
    let name = name.trim_end_matches([' ', '.']);
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    SCRIPTS.contains(&extension.as_str()) || category_of(name) == Category::Program
}

/// A name from a share, made acceptable for a local file.
fn local_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c < ' ' || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_end_matches([' ', '.']);
    if check_new_name(clean, true).is_ok() { clean.to_owned() } else { format!("_{clean}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_untouched_copies_are_removed() {
        let open = tempfile::tempdir().unwrap();
        let copy = |name| {
            std::thread::sleep(Duration::from_millis(2));
            super::copy(&mut &b"content"[..], open.path(), name, &Task::new()).unwrap()
        };
        let (untouched, beside, replaced) = (copy("a.odt"), copy("b.odt"), copy("c.odt"));
        assert!(fs::metadata(&untouched).unwrap().permissions().readonly());
        for changed in [&beside, &replaced] {
            set_folder_writable(changed.parent().unwrap(), true).unwrap();
        }
        fs::write(beside.with_file_name("b2.odt"), "mine").unwrap();
        remove_copy(&replaced).unwrap();
        fs::write(&replaced, "changed").unwrap();
        fs::write(open.path().join("1.part"), "x").unwrap();

        clean(open.path());
        assert!(!untouched.parent().unwrap().exists() && !beside.exists() && !open.path().join("1.part").exists());
        assert_eq!(fs::read(beside.with_file_name("b2.odt")).unwrap(), b"mine");
        assert_eq!(fs::read(&replaced).unwrap(), b"changed");
    }
}
