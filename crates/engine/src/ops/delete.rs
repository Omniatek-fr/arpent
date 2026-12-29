use super::{OpReport, absorb, child, distinct, measure, own};
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Skipped, Task, Volume};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteMode {
    /// Only for a volume whose [`Volume::has_trash`] is true.
    Trash,
    Permanent,
}

/// A link is deleted itself; what it points to is not touched.
pub fn delete(vol: &dyn Volume, paths: &[RelPath], mode: DeleteMode, task: &Task) -> Result<OpReport> {
    if mode == DeleteMode::Trash && !vol.has_trash() {
        return Err(Error::new(ErrorCode::Unsupported, "no trash on this storage"));
    }
    let paths = distinct(paths);
    if paths.iter().any(RelPath::is_root) {
        return Err(Error::new(ErrorCode::Unsupported, "the root cannot be removed"));
    }
    let mut report = OpReport::default();
    let paths = own(vol, paths, &mut report.skipped, task)?;
    match mode {
        DeleteMode::Trash => {
            let mut measured = Vec::with_capacity(paths.len());
            for path in &paths {
                measured.push(measure(vol, std::slice::from_ref(path), task)?);
            }
            task.set_total(measured.iter().map(|m| m.bytes).sum(), measured.iter().map(|m| m.files).sum());
            for (path, m) in paths.iter().zip(measured) {
                task.check()?;
                task.set_current(path.as_str());
                match vol.trash(path) {
                    Ok(()) => {
                        report.files += m.files;
                        report.bytes += m.bytes;
                    }
                    Err(e) => absorb(&mut report.skipped, path, e)?,
                }
                task.add_files(m.files);
                task.add_bytes(m.bytes);
            }
        }
        DeleteMode::Permanent => {
            let m = measure(vol, &paths, task)?;
            task.set_total(m.bytes, m.files);
            for path in &paths {
                task.check()?;
                match vol.stat(path) {
                    Ok(e) => delete_tree(vol, path.clone(), &e, &mut report, task)?,
                    Err(e) => absorb(&mut report.skipped, path, e)?,
                }
            }
        }
    }
    Ok(report)
}

struct Frame {
    dir: RelPath,
    children: std::vec::IntoIter<Entry>,
    /// Nothing was left behind: the folder itself can go.
    empty: bool,
}

fn delete_tree(vol: &dyn Volume, path: RelPath, entry: &Entry, report: &mut OpReport, task: &Task) -> Result<()> {
    let mut stack = Vec::new();
    delete_item(vol, path, entry, &mut stack, report, task)?;
    while let Some(frame) = stack.last_mut() {
        task.check()?;
        if let Some(e) = frame.children.next() {
            let removed = match child(&frame.dir, &e) {
                Ok(path) => delete_item(vol, path, &e, &mut stack, report, task)?,
                Err(s) => skip(report, s),
            };
            // A folder that was entered is on top of the stack and answers later.
            if !removed && let Some(parent) = stack.last_mut() {
                parent.empty = false;
            }
            continue;
        }
        let Some(done) = stack.pop() else { break };
        let removed = done.empty
            && match vol.remove_dir(&done.dir) {
                Ok(()) => true,
                Err(e) => {
                    absorb(&mut report.skipped, &done.dir, e)?;
                    false
                }
            };
        if !removed && let Some(parent) = stack.last_mut() {
            parent.empty = false;
        }
    }
    Ok(())
}

fn skip(report: &mut OpReport, s: Skipped) -> bool {
    report.skipped.push(s);
    false
}

/// Deletes a file or enters a folder. `false` if the item stays.
fn delete_item(
    vol: &dyn Volume,
    path: RelPath,
    entry: &Entry,
    stack: &mut Vec<Frame>,
    report: &mut OpReport,
    task: &Task,
) -> Result<bool> {
    task.set_current(path.as_str());
    if entry.kind == EntryKind::Dir {
        return match vol.list_own(&path) {
            Ok(l) => {
                stack.push(Frame { dir: path, children: l.into_iter(), empty: true });
                Ok(true)
            }
            Err(e) => absorb(&mut report.skipped, &path, e).map(|()| false),
        };
    }
    let result = vol.remove_file(&path);
    task.add_files(1);
    task.add_bytes(entry.size);
    match result {
        Ok(()) => {
            report.files += 1;
            report.bytes += entry.size;
            Ok(true)
        }
        Err(e) => absorb(&mut report.skipped, &path, e).map(|()| false),
    }
}
