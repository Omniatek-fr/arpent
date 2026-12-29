use super::{
    stream::{In, Out},
    verify::Checker,
    write::{Loaded, Meta, Writer, parallel, threads},
};
use crate::{Error, ErrorCode, Result};
use ::zip::{
    CompressionMethod, DateTime, ZipArchive, ZipWriter,
    result::ZipError,
    write::{ExtendedFileOptions, FileOptions},
};
use jiff::{Timestamp, tz::TimeZone};
use std::io::{self, Cursor, Read, Write};

pub(super) struct ZipFile {
    zip: ZipWriter<Out>,
}

impl ZipFile {
    pub fn new(out: Out) -> Self {
        Self { zip: ZipWriter::new(out) }
    }
}

impl Writer for ZipFile {
    fn batch_bytes(&self) -> u64 {
        32 << 20
    }

    fn add_dir(&mut self, name: &str, modified: Option<i64>) -> Result<()> {
        self.zip.add_directory(format!("{name}/"), options(modified)?).map_err(error)
    }

    /// Each thread makes a small ZIP file in memory, and they are joined without
    /// compressing again. One compressor for each part and not for each file: these need
    /// large aligned blocks, that glibc before 2.38 hardly ever uses again once freed.
    fn add_loaded(&mut self, files: Vec<Loaded<'_>>) -> Result<()> {
        let bytes: usize = files.iter().map(|f| f.data.len()).sum();
        let mut parts: Vec<Vec<Loaded>> = Vec::new();
        let mut room = 0;
        for file in files {
            if room == 0 {
                parts.push(Vec::new());
                room = bytes / threads() + 1;
            }
            room = room.saturating_sub(file.data.len());
            if let Some(part) = parts.last_mut() {
                part.push(file);
            }
        }
        for part in parallel(parts, small_zip) {
            self.zip.merge_archive(part?).map_err(error)?;
        }
        Ok(())
    }

    fn add_stream(&mut self, meta: &Meta<'_>, data: &mut dyn Read) -> Result<()> {
        self.zip.start_file(meta.name, file_options(meta)?).map_err(error)?;
        let copied = copy(data, &mut self.zip);
        if copied.is_err() {
            self.zip.abort_file().map_err(error)?;
        }
        Ok(copied?)
    }

    /// The crate itself moves the end of the archive after the bytes of a file given up.
    fn finish(self: Box<Self>) -> Result<()> {
        self.zip.finish().map(drop).map_err(error)
    }
}

fn small_zip(files: Vec<Loaded>) -> Result<ZipArchive<Cursor<Vec<u8>>>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for file in files {
        zip.start_file(file.meta.name, file_options(&file.meta)?).map_err(error)?;
        zip.write_all(&file.data)?;
    }
    zip.finish_into_readable().map_err(error)
}

fn copy(from: &mut dyn Read, to: &mut dyn Write) -> io::Result<()> {
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buf[..n])?;
    }
}

type Options = FileOptions<'static, 'static, ExtendedFileOptions>;

fn file_options(meta: &Meta) -> Result<Options> {
    let method = if meta.stored { CompressionMethod::Stored } else { CompressionMethod::Deflated };
    // With a margin: data that does not compress grows a little.
    let large = meta.size >= u32::MAX as u64 - (64 << 20);
    Ok(options(meta.modified)?.compression_method(method).large_file(large))
}

fn options(modified: Option<i64>) -> Result<Options> {
    let options = Options::default().last_modified_time(DateTime::default());
    let Some(ms) = modified else { return Ok(options) };
    // UTC, to the second, signed in practice: what unzip and 7-Zip read first.
    let options = match i32::try_from(ms.div_euclid(1000)) {
        Ok(seconds) => options.with_extended_timestamp(Some(seconds as u32), None, None).map_err(error)?,
        Err(_) => options,
    };
    // The old field is in local time, from 1980 on. Windows Explorer reads this one.
    let Ok(time) = Timestamp::from_millisecond(ms) else { return Ok(options) };
    let t = time.to_zoned_datetime(TimeZone::system());
    let [month, day, hour, minute, second] = [t.month(), t.day(), t.hour(), t.minute(), t.second()].map(|n| n as u8);
    match DateTime::from_date_and_time(t.year().max(0) as u16, month, day, hour, minute, second) {
        Ok(time) => Ok(options.last_modified_time(time)),
        Err(_) => Ok(options),
    }
}

pub(super) fn read_all(archive: In, checker: &mut Checker) -> Result<()> {
    let mut zip = ZipArchive::new(archive).map_err(error)?;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(error)?;
        let name = std::str::from_utf8(file.name_raw())
            .map_err(|_| Error::new(ErrorCode::VerificationFailed, "a name is not valid Unicode"))?
            .to_owned();
        match name.strip_suffix('/') {
            Some(folder) => checker.folder(folder)?,
            None => checker.file(&name, &mut file)?,
        }
    }
    Ok(())
}

fn error(e: ZipError) -> Error {
    match e {
        ZipError::Io(e) => e.into(),
        e => Error::new(ErrorCode::Io, format!("zip: {e}")),
    }
}
