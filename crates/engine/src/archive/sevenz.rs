use super::{
    stream::{In, Out},
    verify::Checker,
    write::{Loaded, Meta, Writer, threads},
};
use crate::{Error, ErrorCode, Result};
use sevenz_rust2::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime, Password, SourceReader,
    encoder_options::Lzma2Options,
};
use std::io::{Cursor, Read};

/// On mixed data, level 5 gains 2 % of size for three times the work.
const LEVEL: u32 = 3;
const DICTIONARY: u32 = 4 << 20;
/// Each thread compresses a chunk of its own.
const CHUNK: u64 = 8 << 20;

pub(super) struct SevenZFile {
    archive: ArchiveWriter<Out>,
    out: Out,
}

impl SevenZFile {
    pub fn new(out: Out) -> Result<Self> {
        Ok(Self { archive: ArchiveWriter::new(out.clone()).map_err(error)?, out })
    }

    fn set_method(&mut self, stored: bool, bytes: u64) {
        let method = if stored {
            EncoderConfiguration::new(EncoderMethod::COPY)
        } else {
            let workers = bytes.div_ceil(CHUNK).clamp(1, threads() as u64) as u32;
            let mut options = Lzma2Options::from_level_mt(LEVEL, workers, CHUNK);
            options.set_dictionary_size(DICTIONARY);
            EncoderConfiguration::new(EncoderMethod::LZMA2).with_options(options.into())
        };
        self.archive.set_content_methods(vec![method]);
    }
}

impl Writer for SevenZFile {
    fn batch_bytes(&self) -> u64 {
        // A chunk for each of the 8 threads.
        8 * CHUNK
    }

    fn add_dir(&mut self, name: &str, modified: Option<i64>) -> Result<()> {
        let entry = dated(ArchiveEntry::new_directory(name), modified);
        self.archive.push_archive_entry::<&[u8]>(entry, None).map(drop).map_err(error)
    }

    /// All the files that compress go together in one solid block.
    fn add_loaded(&mut self, files: Vec<Loaded<'_>>) -> Result<()> {
        let (empty, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.data.is_empty());
        for file in empty {
            let entry = dated(ArchiveEntry::new_file(file.meta.name), file.meta.modified);
            self.archive.push_archive_entry::<&[u8]>(entry, None).map_err(error)?;
        }
        let (stored, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.meta.stored);
        for (group, is_stored) in [(stored, true), (files, false)] {
            if group.is_empty() {
                continue;
            }
            self.set_method(is_stored, group.iter().map(|f| f.meta.size).sum());
            let (entries, data) = group
                .into_iter()
                .map(|f| {
                    let entry = dated(ArchiveEntry::new_file(f.meta.name), f.meta.modified);
                    (entry, SourceReader::new(Cursor::new(f.data)))
                })
                .unzip();
            self.archive.push_archive_entries(entries, data).map_err(error)?;
        }
        Ok(())
    }

    fn add_stream(&mut self, meta: &Meta<'_>, data: &mut dyn Read) -> Result<()> {
        self.set_method(meta.stored, meta.size);
        let entry = dated(ArchiveEntry::new_file(meta.name), meta.modified);
        self.archive.push_archive_entry(entry, Some(data)).map(drop).map_err(error)
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.out.skip_leftovers()?;
        Ok(self.archive.finish().map(drop)?)
    }
}

fn dated(mut entry: ArchiveEntry, modified: Option<i64>) -> ArchiveEntry {
    // 100 ns units since 1601.
    let time = modified
        .and_then(|ms| ms.checked_mul(10_000))
        .and_then(|t| u64::from(NtTime::UNIX_EPOCH).checked_add_signed(t));
    if let Some(time) = time {
        entry.has_last_modified_date = true;
        entry.last_modified_date = NtTime::new(time);
    }
    // FILE_ATTRIBUTE_DIRECTORY or FILE_ATTRIBUTE_ARCHIVE, as 7-Zip does.
    entry.has_windows_attributes = true;
    entry.windows_attributes = if entry.is_directory { 0x10 } else { 0x20 };
    entry
}

pub(super) fn read_all(archive: In, checker: &mut Checker) -> Result<()> {
    let mut archive = ArchiveReader::new(archive, Password::empty()).map_err(error)?;
    archive.set_thread_count(threads() as u32);
    archive
        .for_each_entries(|entry, data| {
            if entry.is_directory() { checker.folder(entry.name()) } else { checker.file(entry.name(), data) }
                .map_err(|e| sevenz_rust2::Error::Io(e.into(), "".into()))?;
            Ok(true)
        })
        .map_err(error)
}

fn error(e: sevenz_rust2::Error) -> Error {
    match e {
        sevenz_rust2::Error::Io(e, _) | sevenz_rust2::Error::FileOpen(e, _) => e.into(),
        e => Error::new(ErrorCode::Io, format!("7z: {e}")),
    }
}
