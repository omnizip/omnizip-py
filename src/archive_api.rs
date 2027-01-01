//! Core omnizip archive API for Python: archive reading/extraction,
//! creation, and file/directory convenience helpers over the
//! omnizip-rs container crates.
//!
//! File helpers (`compress_file`, `decompress_file`, `compress_directory`)
//! and `extract_archive` use the engine's bounded-memory streaming APIs
//! where the format supports them (streaming gzip/raw-deflate/zstd/bzip2
//! codecs, `TarStreamWriter`, `ZipStreamWriter`,
//! `omnizip::extraction::extract_to_dir_with_options`). The remaining
//! one-shot codec and container cases are documented in the README memory
//! contract; `compress_file_chunked` / `decompress_file_chunked` expose
//! the engine's explicit-budget `OZCK` chunked file helper for any codec.

use omnizip::archive_core::security::{ExtractionBudget, SecurityPolicy};
use omnizip::archive_core::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, EntryKind, NewEntry, WriteOptions,
};
use omnizip::codecs::chunked::{self, ChunkedFileOptions, ChunkedFileStats, SpillStrategy};
use omnizip::codecs::streaming::{ChunkedStreamEncoder, StreamingEncoder};
use omnizip::codecs::{Codec, CodecId, CompressionLevel};
use omnizip::extraction::{
    extract_to_dir_with_options, StreamExtractOptions, MAX_TAR_METADATA_BYTES,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyTuple};
use std::fs::File;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

fn err(msg: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(msg.to_string())
}

/// Chunk size for the engine's bounded streaming multi-frame encoders
/// (zstd, bzip2) and `tar.bz2`: 1 MiB keeps peak memory small while
/// amortizing frame headers.
const STREAM_ENCODER_CHUNK: usize = 1024 * 1024;
/// Fixed copy-buffer size for streaming decoders and file copies.
const STREAM_COPY_BUFFER: usize = 64 * 1024;
/// Compressed-input read cap for streaming gzip decoding (matches the
/// engine's streaming extractor): bounds how much decompressed output one
/// decoder step may buffer.
const GZIP_INPUT_CHUNK: usize = 1024;
/// Bytes of the source probed for magic-byte format detection.
const DETECT_HEAD_LEN: usize = 512;

/// Codec names accepted by `compress_file_chunked` / `decompress_file_chunked`.
const CHUNKED_CODECS: &[&str] = &[
    "zstd",
    "bzip2",
    "xz",
    "lzma",
    "brotli",
    "libdeflate",
    "zlib",
    "deflate64",
    "lz4",
    "lz4hc",
    "snappy",
    "ppmd7",
    "ppmd8",
    "zpaq",
    "glza",
    "fsst",
    "ricepp",
    "blosc",
    "flac",
];

static STAGED_SEQ: AtomicU64 = AtomicU64::new(0);

/// A same-directory temporary output path, renamed over the destination on
/// success and removed on failure.
///
/// Streaming writers target the temporary file so an in-place call
/// (`input_path == output_path`) and a mid-stream failure never clobber an
/// existing destination file.
struct StagedFile {
    final_path: PathBuf,
    temp_path: PathBuf,
    armed: bool,
}

impl StagedFile {
    fn new(final_path: &str) -> Self {
        let target = PathBuf::from(final_path);
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let name = target.file_name().map_or_else(
            || "output".to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let seq = STAGED_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let temp_path = parent.join(format!(
            ".{name}.omnizip-tmp-{}-{nanos}-{seq}",
            std::process::id()
        ));
        Self {
            final_path: target,
            temp_path,
            armed: true,
        }
    }

    fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    fn create(&self) -> Result<File, String> {
        File::create(&self.temp_path)
            .map_err(|e| format!("cannot write {}: {e}", self.final_path.display()))
    }

    fn commit(mut self) -> Result<(), String> {
        std::fs::rename(&self.temp_path, &self.final_path)
            .map_err(|e| format!("cannot write {}: {e}", self.final_path.display()))?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}

/// `std::io::Write` adapter that drives an engine [`ChunkedStreamEncoder`]
/// (the zstd / bzip2 streaming encoders) and emits each completed chunk to
/// the sink as it fills. Peak memory is the encoder's chunk buffer plus one
/// compressed chunk.
struct ChunkedStreamWriter<W: Write> {
    inner: W,
    encoder: Option<ChunkedStreamEncoder>,
}

impl<W: Write> ChunkedStreamWriter<W> {
    fn new(inner: W, encoder: ChunkedStreamEncoder) -> Self {
        Self {
            inner,
            encoder: Some(encoder),
        }
    }

    fn finish(mut self) -> Result<W, String> {
        let encoder = self
            .encoder
            .take()
            .ok_or_else(|| "stream encoder already finished".to_string())?;
        let tail = encoder.finish().map_err(|e| e.to_string())?;
        self.inner
            .write_all(&tail)
            .map_err(|e| format!("cannot write stream trailer: {e}"))?;
        self.inner
            .flush()
            .map_err(|e| format!("cannot flush stream: {e}"))?;
        Ok(self.inner)
    }
}

impl<W: Write> Write for ChunkedStreamWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let encoder = self
            .encoder
            .as_mut()
            .ok_or_else(|| io::Error::other("stream encoder already finished"))?;
        encoder.write(buf).map_err(io::Error::other)?;
        let out = encoder.take_output();
        self.inner.write_all(&out)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// `Read` wrapper returning at most `cap` bytes per call, bounding how much
/// compressed input a streaming decoder consumes in one step.
struct ChunkCapReader<R> {
    inner: R,
    cap: usize,
}

impl<R> ChunkCapReader<R> {
    fn new(inner: R, cap: usize) -> Self {
        Self {
            inner,
            cap: cap.max(1),
        }
    }
}

impl<R: Read> Read for ChunkCapReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let want = buf.len().min(self.cap);
        self.inner.read(&mut buf[..want])
    }
}

fn copy_stream<R: Read, W: Write>(reader: &mut R, writer: &mut W) -> Result<u64, String> {
    let mut buf = vec![0u8; STREAM_COPY_BUFFER];
    let mut total = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("stream decode failed: {e}"))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("cannot write output: {e}"))?;
        total += n as u64;
    }
    Ok(total)
}

/// Read at most `max` bytes from the start of `path` (bounded format probe).
fn read_head(path: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let mut buf = vec![0u8; max];
    let mut filled = 0usize;
    while filled < max {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("cannot read {path}: {e}")),
        }
    }
    buf.truncate(filled);
    Ok(buf)
}

fn open_archive_reader(
    data: &[u8],
    password: Option<&str>,
) -> Result<Box<dyn ArchiveReader>, String> {
    use omnizip::archive_core::detect::{detect_format, FormatKind};
    match detect_format(data) {
        FormatKind::Zip => Ok(Box::new(
            omnizip::zip::ZipReader::from_bytes(data).map_err(|e| e.to_string())?,
        )),
        FormatKind::Tar => Ok(Box::new(
            omnizip::tar::TarReader::from_bytes(data).map_err(|e| e.to_string())?,
        )),
        FormatKind::Cpio => Ok(Box::new(
            omnizip::cpio::CpioReader::from_bytes(data).map_err(|e| e.to_string())?,
        )),
        FormatKind::SevenZip => Ok(Box::new(
            omnizip::sevenzip::reader::SevenZipReader::from_bytes_with_password(data, password)
                .map_err(|e| e.to_string())?,
        )),
        FormatKind::Rar5 => match password {
            Some(p) => omnizip::rar::rar5::Rar5Reader::from_bytes_with_password(data, p)
                .map(|r| Box::new(r) as Box<dyn ArchiveReader>)
                .map_err(|e| e.to_string()),
            None => omnizip::rar::rar5::Rar5Reader::from_bytes(data)
                .map(|r| Box::new(r) as Box<dyn ArchiveReader>)
                .map_err(|e| e.to_string()),
        },
        FormatKind::Rar4 => match password {
            Some(p) => omnizip::rar::rar3::Rar4Reader::from_bytes_with_password(data, p)
                .map(|r| Box::new(r) as Box<dyn ArchiveReader>)
                .map_err(|e| e.to_string()),
            None => omnizip::rar::rar3::Rar4Reader::from_bytes(data)
                .map(|r| Box::new(r) as Box<dyn ArchiveReader>)
                .map_err(|e| e.to_string()),
        },
        // Compressed tar streams: decompress the outer codec, then open
        // the contained tar archive.
        FormatKind::Gzip => {
            let inner = crate::core_api::decompress_inner(data, "gzip", None)?;
            open_archive_reader(&inner, password)
        }
        FormatKind::Bzip2 => {
            let inner = crate::core_api::decompress_inner(data, "bzip2", None)?;
            open_archive_reader(&inner, password)
        }
        FormatKind::Xz => {
            let inner = crate::core_api::decompress_inner(data, "xz", None)?;
            open_archive_reader(&inner, password)
        }
        FormatKind::Zstd => {
            let inner = crate::core_api::decompress_inner(data, "zstd", None)?;
            open_archive_reader(&inner, password)
        }
        FormatKind::Lz4 => {
            let inner = crate::core_api::decompress_inner(data, "lz4", None)?;
            open_archive_reader(&inner, password)
        }
        FormatKind::LzmaAlone | FormatKind::Lzip => {
            let codec = if matches!(detect_format(data), FormatKind::Lzip) {
                "lzip"
            } else {
                "lzma-alone"
            };
            let inner = crate::core_api::decompress_inner(data, codec, None)?;
            open_archive_reader(&inner, password)
        }
        _ => {
            if let Some(reader) = [
                omnizip::iso::reader::IsoReader::from_bytes(data)
                    .ok()
                    .map(|r| Box::new(r) as Box<dyn ArchiveReader>),
                omnizip::rpm::reader::RpmReader::from_bytes(data)
                    .ok()
                    .map(|r| Box::new(r) as Box<dyn ArchiveReader>),
                omnizip::xar::reader::XarReader::from_bytes(data)
                    .ok()
                    .map(|r| Box::new(r) as Box<dyn ArchiveReader>),
                omnizip::ole::reader::OleReader::from_bytes(data)
                    .ok()
                    .map(|r| Box::new(r) as Box<dyn ArchiveReader>),
            ]
            .into_iter()
            .flatten()
            .next()
            {
                return Ok(reader);
            }
            Err("unsupported or unrecognized archive format".to_string())
        }
    }
}

fn entry_dict(py: Python<'_>, entry: &ArchiveEntry) -> PyResult<Py<PyAny>> {
    let d = PyDict::new(py);
    d.set_item("name", entry.name.clone())?;
    d.set_item("size", entry.size)?;
    d.set_item("compressed_size", entry.compressed_size)?;
    d.set_item("crc32", entry.crc32)?;
    d.set_item("mtime", entry.mtime)?;
    d.set_item("mode", entry.mode)?;
    d.set_item("method", entry.method)?;
    match &entry.kind {
        EntryKind::Regular => {
            d.set_item("kind", "file")?;
            d.set_item("link_target", py.None())?;
        }
        EntryKind::Directory => {
            d.set_item("kind", "directory")?;
            d.set_item("link_target", py.None())?;
        }
        EntryKind::Symlink(t) => {
            d.set_item("kind", "symlink")?;
            d.set_item("link_target", t.clone())?;
        }
        EntryKind::HardLink(t) => {
            d.set_item("kind", "hardlink")?;
            d.set_item("link_target", t.clone())?;
        }
        EntryKind::Other(v) => {
            d.set_item("kind", format!("other:{v}"))?;
            d.set_item("link_target", py.None())?;
        }
    }
    Ok(d.into_any().unbind())
}

fn entries_as_list(py: Python<'_>, entries: &[ArchiveEntry]) -> PyResult<Vec<Py<PyAny>>> {
    entries
        .iter()
        .map(|e| entry_dict(py, e))
        .collect::<PyResult<Vec<_>>>()
}

/// An opened omnizip archive.
#[pyclass(name = "Archive", unsendable)]
struct PyArchive {
    reader: Box<dyn ArchiveReader>,
    entries: Vec<ArchiveEntry>,
}

impl PyArchive {
    fn open_bytes(data: &[u8], password: Option<&str>) -> Result<Self, String> {
        let mut reader = open_archive_reader(data, password)?;
        let entries = reader.entries().map_err(|e| e.to_string())?;
        Ok(Self { reader, entries })
    }

    fn index_of(&self, entry: &Bound<'_, PyAny>) -> PyResult<usize> {
        if let Ok(index) = entry.extract::<usize>() {
            if index < self.entries.len() {
                return Ok(index);
            }
            return Err(PyValueError::new_err(format!(
                "entry index {index} out of range (archive has {} entries)",
                self.entries.len()
            )));
        }
        if let Ok(name) = entry.extract::<String>() {
            if let Some(index) = self.entries.iter().position(|e| e.name == name) {
                return Ok(index);
            }
            return Err(PyValueError::new_err(format!(
                "entry '{name}' not found in archive"
            )));
        }
        Err(PyTypeError::new_err(
            "entry must be an integer index or entry name string",
        ))
    }

    fn extract_with_policy(
        &mut self,
        output_dir: &str,
        policy: &SecurityPolicy,
    ) -> PyResult<Vec<String>> {
        let out = Path::new(output_dir);
        std::fs::create_dir_all(out)
            .map_err(|e| err(format!("cannot create {output_dir}: {e}")))?;
        self.reader
            .extract_to(out, policy)
            .map_err(|e| err(e.to_string()))?;
        Ok(self.entries.iter().map(|e| e.name.clone()).collect())
    }
}

#[pymethods]
impl PyArchive {
    /// Open an archive from a file path.
    #[staticmethod]
    #[pyo3(signature = (path, password = None))]
    fn open(path: &str, password: Option<&str>) -> PyResult<PyArchive> {
        let data = std::fs::read(path).map_err(|e| err(format!("cannot read {path}: {e}")))?;
        Self::open_bytes(&data, password).map_err(err)
    }

    /// Open an archive from raw bytes.
    #[staticmethod]
    #[pyo3(signature = (data, password = None))]
    fn from_bytes(data: &[u8], password: Option<&str>) -> PyResult<PyArchive> {
        PyArchive::open_bytes(data, password).map_err(err)
    }

    /// Archive entries as a list of dictionaries.
    fn entries(&self, py: Python<'_>) -> PyResult<Vec<Py<PyAny>>> {
        entries_as_list(py, &self.entries)
    }

    /// Entry names in archive order.
    fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.name.clone()).collect()
    }

    /// Read one entry's uncompressed bytes by index or name.
    fn read(&mut self, py: Python<'_>, entry: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let index = self.index_of(entry)?;
        let data = self
            .reader
            .read_entry(index)
            .map_err(|e| err(e.to_string()))?;
        Ok(PyBytes::new(py, &data).into())
    }

    /// Extract every entry under `output_dir` using the security policy
    /// (no path traversal, symlink escapes, or policy-bound violations).
    #[pyo3(signature = (
        output_dir,
        max_entry_size = None,
        max_total_size = None,
        max_ratio = None,
        max_entry_count = None
    ))]
    fn extract(
        &mut self,
        output_dir: &str,
        max_entry_size: Option<u64>,
        max_total_size: Option<u64>,
        max_ratio: Option<u64>,
        max_entry_count: Option<u64>,
    ) -> PyResult<Vec<String>> {
        let policy = build_policy(max_entry_size, max_total_size, max_ratio, max_entry_count);
        self.extract_with_policy(output_dir, &policy)
    }
}

fn extract_bytes(py: Python<'_>, entries: &Bound<'_, PyAny>) -> PyResult<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    if let Ok(dict) = entries.cast::<PyDict>() {
        for (k, v) in dict.iter() {
            let name: String = k.extract()?;
            let data: Vec<u8> = v.extract()?;
            out.push((name, data));
        }
        return Ok(out);
    }
    if let Ok(iter) = entries.try_iter() {
        for item in iter {
            let item = item?;
            let pair = item.cast::<PyTuple>().map_err(|_| {
                PyTypeError::new_err("entries sequence must contain (name, bytes) pairs")
            })?;
            if pair.len() != 2 {
                return Err(PyTypeError::new_err(
                    "entries sequence must contain (name, bytes) pairs",
                ));
            }
            let name: String = pair.get_item(0)?.extract()?;
            let value = pair.get_item(1)?;
            let data: Vec<u8> = if let Ok(b) = value.cast::<PyBytes>() {
                b.as_bytes().to_vec()
            } else {
                value.extract()?
            };
            out.push((name, data));
        }
        let _ = py;
        return Ok(out);
    }
    Err(PyTypeError::new_err(
        "entries must be a dict[str, bytes] or a sequence of (name, bytes) pairs",
    ))
}

fn infer_archive_format(path: &str, explicit: Option<&str>) -> String {
    if let Some(f) = explicit {
        return f.to_ascii_lowercase();
    }
    let lower = path.to_ascii_lowercase();
    for (suffix, fmt) in [
        (".tar.gz", "tar.gz"),
        (".tgz", "tar.gz"),
        (".tar.bz2", "tar.bz2"),
        (".tbz2", "tar.bz2"),
        (".tar.xz", "tar.xz"),
        (".txz", "tar.xz"),
        (".zip", "zip"),
        (".tar", "tar"),
        (".7z", "7z"),
        (".cpio", "cpio"),
        (".xar", "xar"),
        (".iso", "iso"),
        (".rpm", "rpm"),
        (".ole", "ole"),
        (".cab", "cab"),
    ] {
        if lower.ends_with(suffix) {
            return fmt.to_string();
        }
    }
    "zip".to_string()
}

fn build_archive(entries: &[(String, Vec<u8>)], format: &str) -> Result<Vec<u8>, String> {
    let opts = WriteOptions::deterministic();
    let fmt = format.to_ascii_lowercase();
    let map = |e: omnizip::archive_core::ArchiveError| e.to_string();
    match fmt.as_str() {
        "zip" => {
            let mut w = omnizip::zip::ZipWriter::new();
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes().map_err(map)
        }
        "tar" => {
            let mut w = omnizip::tar::TarWriter::new();
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes().map_err(map)
        }
        "cpio" => {
            let mut w = omnizip::cpio::CpioWriter::new();
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes().map_err(map)
        }
        "xar" => {
            let mut w = omnizip::xar::writer::XarWriter::new();
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes(&opts).map_err(map)
        }
        "7z" | "sevenzip" => {
            let mut w = omnizip::sevenzip::writer::SevenZipWriter::new(
                omnizip::sevenzip::writer::SevenZipMethod::Lzma2,
            );
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes(&opts).map_err(map)
        }
        "iso" => {
            let mut w = omnizip::iso::writer::IsoWriter::new("OMNIZIP");
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes(&opts).map_err(map)
        }
        "rpm" => {
            let mut w = omnizip::rpm::writer::RpmWriter::new("omnizip", "1.0", "1");
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes(&opts).map_err(map)
        }
        "ole" => {
            let mut w = omnizip::ole::writer::OleWriter::new();
            for (name, data) in entries {
                w.add_file(&NewEntry::file(name.as_str(), &opts), data, &opts)
                    .map_err(map)?;
            }
            w.finish_bytes().map_err(map)
        }
        "tar.gz" => {
            let tar = build_archive(entries, "tar")?;
            let gz = omnizip::archive_core::formats::gzip::compress(
                &tar,
                &omnizip::archive_core::formats::gzip::GzipOptions::default(),
            )
            .map_err(|e| e.to_string())?;
            Ok(gz)
        }
        "tar.bz2" => {
            let tar = build_archive(entries, "tar")?;
            omnizip::bzip2::Bzip2Codec
                .compress(&tar, omnizip::codecs::CompressionLevel::default())
                .map_err(|e| e.to_string())
        }
        "tar.xz" => {
            let tar = build_archive(entries, "tar")?;
            omnizip::lzma::xz_compress(&tar).map_err(|e| e.to_string())
        }
        other => Err(format!(
            "unsupported archive creation format '{other}' (supported: zip, tar, 7z, cpio, xar, iso, rpm, ole, tar.gz, tar.bz2, tar.xz)"
        )),
    }
}

/// Create archive bytes from entries (dict or sequence of (name, bytes) pairs).
#[pyfunction]
#[pyo3(signature = (entries, format = "zip"))]
pub fn create_bytes(
    py: Python<'_>,
    entries: &Bound<'_, PyAny>,
    format: &str,
) -> PyResult<Py<PyAny>> {
    let items = extract_bytes(py, entries)?;
    let bytes = build_archive(&items, format).map_err(err)?;
    Ok(PyBytes::new(py, &bytes).into())
}

/// Create an archive file at `path` from entries.
#[pyfunction]
#[pyo3(signature = (path, entries, format = None))]
pub fn create_archive(
    py: Python<'_>,
    path: &str,
    entries: &Bound<'_, PyAny>,
    format: Option<&str>,
) -> PyResult<String> {
    let fmt = infer_archive_format(path, format);
    let items = extract_bytes(py, entries)?;
    let bytes = build_archive(&items, &fmt).map_err(err)?;
    std::fs::write(path, bytes).map_err(|e| err(format!("cannot write {path}: {e}")))?;
    Ok(path.to_string())
}

/// Open an archive file and return its entry dictionaries.
#[pyfunction]
#[pyo3(signature = (path, password = None))]
pub fn list_archive(
    py: Python<'_>,
    path: &str,
    password: Option<&str>,
) -> PyResult<Vec<Py<PyAny>>> {
    let data = std::fs::read(path).map_err(|e| err(format!("cannot read {path}: {e}")))?;
    let archive = PyArchive::open_bytes(&data, password).map_err(err)?;
    entries_as_list(py, &archive.entries)
}

/// Read one entry from an archive file by name (or index string).
#[pyfunction]
#[pyo3(signature = (path, entry, password = None))]
pub fn read_from_archive(
    py: Python<'_>,
    path: &str,
    entry: &Bound<'_, PyAny>,
    password: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let data = std::fs::read(path).map_err(|e| err(format!("cannot read {path}: {e}")))?;
    let mut archive = PyArchive::open_bytes(&data, password).map_err(err)?;
    let index = archive.index_of(entry)?;
    let out = archive
        .reader
        .read_entry(index)
        .map_err(|e| err(e.to_string()))?;
    Ok(PyBytes::new(py, &out).into())
}

fn build_policy(
    max_entry_size: Option<u64>,
    max_total_size: Option<u64>,
    max_ratio: Option<u64>,
    max_entry_count: Option<u64>,
) -> SecurityPolicy {
    let mut policy = SecurityPolicy::default();
    if let Some(v) = max_entry_size {
        policy.max_entry_size = Some(v);
    }
    if let Some(v) = max_total_size {
        policy.max_total_size = Some(v);
    }
    if let Some(v) = max_ratio {
        policy.max_ratio = Some(v);
    }
    if let Some(v) = max_entry_count {
        policy.max_entry_count = Some(v);
    }
    policy
}

/// Streaming-extraction input kinds recognized by the engine's
/// `extract_to_dir` path.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamKind {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarZst,
    TarXz,
    Gzip,
    Bzip2,
    Zstd,
    Xz,
}

fn source_basename(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("archive")
        .to_string()
}

fn strip_last_extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((base, _)) if !base.is_empty() => base.to_string(),
        _ => name.to_string(),
    }
}

fn is_gzip_magic(head: &[u8]) -> bool {
    head.len() >= 2 && head[0] == 0x1F && head[1] == 0x8B
}

fn is_zip_magic(head: &[u8]) -> bool {
    head.len() >= 4
        && head[0] == b'P'
        && head[1] == b'K'
        && matches!(&head[2..4], [0x03, 0x04] | [0x05, 0x06] | [0x07, 0x08])
}

fn is_xz_magic(head: &[u8]) -> bool {
    head.len() >= 6 && head[..6] == [0xFD, b'7', b'z', b'X', b'Z', 0x00]
}

fn is_zstd_magic(head: &[u8]) -> bool {
    head.len() >= 4 && head[..4] == [0x28, 0xB5, 0x2F, 0xFD]
}

fn is_bzip2_magic(head: &[u8]) -> bool {
    head.len() >= 4 && &head[..3] == b"BZh" && (b'1'..=b'9').contains(&head[3])
}

fn has_tar_suffix(lower: &str, suffixes: &[&str], exts: &[&str]) -> bool {
    suffixes.iter().any(|s| lower.ends_with(s)) || exts.iter().any(|e| lower.ends_with(e))
}

/// Read up to 512 decompressed bytes and report whether they start a TAR.
fn read_prefix_tar<R: Read>(mut reader: R) -> Result<bool, String> {
    let mut buf = [0u8; 512];
    let mut filled = 0usize;
    while filled < buf.len() {
        let n = reader
            .read(&mut buf[filled..])
            .map_err(|e| format!("stream probe failed: {e}"))?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(omnizip::extraction::detect_bytes(&buf[..filled]) == Some("tar"))
}

fn stream_kind_for_path(path: &Path, head: &[u8]) -> Result<Option<StreamKind>, String> {
    let lower = source_basename(path).to_ascii_lowercase();
    let open = || File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()));
    if is_gzip_magic(head) {
        if has_tar_suffix(&lower, &[".tar.gz"], &[".tgz"]) {
            return Ok(Some(StreamKind::TarGz));
        }
        let reader = omnizip::archive_core::formats::gzip::gzip_reader(ChunkCapReader::new(
            open()?,
            GZIP_INPUT_CHUNK,
        ));
        return Ok(Some(if read_prefix_tar(reader)? {
            StreamKind::TarGz
        } else {
            StreamKind::Gzip
        }));
    }
    if is_zip_magic(head) {
        return Ok(Some(StreamKind::Zip));
    }
    if is_xz_magic(head) {
        return Ok(Some(if has_tar_suffix(&lower, &[".tar.xz"], &[".txz"]) {
            StreamKind::TarXz
        } else {
            StreamKind::Xz
        }));
    }
    if is_zstd_magic(head) {
        if has_tar_suffix(&lower, &[".tar.zst", ".tar.zstd"], &[".tzst"]) {
            return Ok(Some(StreamKind::TarZst));
        }
        let reader = omnizip::zstd::zstd_reader(open()?);
        return Ok(Some(if read_prefix_tar(reader)? {
            StreamKind::TarZst
        } else {
            StreamKind::Zstd
        }));
    }
    if is_bzip2_magic(head) {
        if has_tar_suffix(&lower, &[".tar.bz2"], &[".tbz2", ".tbz"]) {
            return Ok(Some(StreamKind::TarBz2));
        }
        let reader = omnizip::bzip2::Bz2Reader::new(open()?);
        return Ok(Some(if read_prefix_tar(reader)? {
            StreamKind::TarBz2
        } else {
            StreamKind::Bzip2
        }));
    }
    if omnizip::extraction::detect_bytes(head) == Some("tar") {
        return Ok(Some(StreamKind::Tar));
    }
    let ext = Path::new(&lower).extension().and_then(|e| e.to_str());
    match ext {
        Some("tar") => Ok(Some(StreamKind::Tar)),
        Some("zip" | "epub" | "idml" | "jar") => Ok(Some(StreamKind::Zip)),
        _ => Ok(None),
    }
}

fn list_tar_names<R: Read>(reader: R) -> Result<Vec<String>, String> {
    let mut tar = omnizip::tar::TarStreamReader::new(reader);
    tar.set_metadata_limit(Some(MAX_TAR_METADATA_BYTES));
    let mut names = Vec::new();
    while let Some(entry) = tar.next_entry().map_err(|e| e.to_string())? {
        names.push(entry.name);
    }
    Ok(names)
}

fn list_zip_names(path: &Path, policy: &SecurityPolicy) -> Result<Vec<String>, String> {
    let reader = omnizip::zip::ZipStreamReader::<File>::open_with_policy(path, policy)
        .map_err(|e| e.to_string())?;
    Ok(reader.entries().iter().map(|e| e.name.clone()).collect())
}

/// Decode an XZ stream under the policy's remaining stream limit (the
/// engine's bounded buffered fallback: no incremental XZ decoder exists).
fn decode_xz_file(path: &Path, policy: &SecurityPolicy) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let budget = ExtractionBudget::new();
    budget.set_input_bytes(data.len() as u64);
    let cap = budget
        .remaining_stream_limit(policy)
        .map_or(usize::MAX, |l| usize::try_from(l).unwrap_or(usize::MAX));
    omnizip::lzma::xz_decompress_with_limit(&data, cap).map_err(|e| e.to_string())
}

fn open_input(path: &Path) -> Result<File, String> {
    File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Try bounded-memory streaming extraction. Returns `Ok(None)` when the
/// input is not one of the engine's streaming extraction formats, so the
/// caller falls back to the byte-backed archive reader.
fn try_stream_extract(
    path: &str,
    output_dir: &str,
    policy: &SecurityPolicy,
    buffer_size: Option<usize>,
) -> Result<Option<Vec<String>>, String> {
    let p = Path::new(path);
    let head = read_head(path, DETECT_HEAD_LEN)?;
    let Some(kind) = stream_kind_for_path(p, &head)? else {
        return Ok(None);
    };
    let names = match kind {
        StreamKind::Zip => list_zip_names(p, policy)?,
        StreamKind::Tar => list_tar_names(open_input(p)?)?,
        StreamKind::TarGz => {
            let decoder = omnizip::archive_core::formats::gzip::gzip_reader(ChunkCapReader::new(
                open_input(p)?,
                GZIP_INPUT_CHUNK,
            ));
            list_tar_names(decoder)?
        }
        StreamKind::TarBz2 => list_tar_names(omnizip::bzip2::Bz2Reader::new(open_input(p)?))?,
        StreamKind::TarZst => list_tar_names(omnizip::zstd::zstd_reader(open_input(p)?))?,
        StreamKind::TarXz | StreamKind::Xz => {
            let decoded = decode_xz_file(p, policy)?;
            let tar_payload = kind == StreamKind::TarXz
                || omnizip::extraction::detect_bytes(decoded.get(..512).unwrap_or(&decoded))
                    == Some("tar");
            if tar_payload {
                list_tar_names(Cursor::new(decoded))?
            } else {
                vec![strip_last_extension(&source_basename(p))]
            }
        }
        StreamKind::Gzip | StreamKind::Bzip2 | StreamKind::Zstd => {
            vec![strip_last_extension(&source_basename(p))]
        }
    };
    let mut options = StreamExtractOptions::new().with_policy(policy.clone());
    if let Some(size) = buffer_size {
        options = options.with_buffer_size(size);
    }
    extract_to_dir_with_options(p, Path::new(output_dir), &options).map_err(|e| e.to_string())?;
    Ok(Some(names))
}

/// Extract an archive file into `output_dir`; returns the entry names.
///
/// Uses the engine's bounded-memory streaming extraction
/// (`extract_to_dir_with_options`) for zip, tar, tar.gz, tar.bz2,
/// tar.zst, single-file gzip/bzip2/zstd/xz streams (tar.xz through the
/// engine's bounded buffered fallback), enforcing `SecurityPolicy`
/// (`max_entry_size`, `max_total_size`, `max_ratio`, `max_entry_count`,
/// plus traversal/symlink-escape rejection). Password-protected and other
/// formats fall back to the byte-backed archive reader with the same
/// policy bounds.
#[pyfunction]
#[pyo3(signature = (
    path,
    output_dir,
    password = None,
    max_entry_size = None,
    max_total_size = None,
    max_ratio = None,
    max_entry_count = None,
    buffer_size = None
))]
#[allow(clippy::too_many_arguments)]
pub fn extract_archive(
    path: &str,
    output_dir: &str,
    password: Option<&str>,
    max_entry_size: Option<u64>,
    max_total_size: Option<u64>,
    max_ratio: Option<u64>,
    max_entry_count: Option<u64>,
    buffer_size: Option<usize>,
) -> PyResult<Vec<String>> {
    let policy = build_policy(max_entry_size, max_total_size, max_ratio, max_entry_count);
    if password.is_none() {
        if let Some(names) =
            try_stream_extract(path, output_dir, &policy, buffer_size).map_err(err)?
        {
            return Ok(names);
        }
    }
    let data = std::fs::read(path).map_err(|e| err(format!("cannot read {path}: {e}")))?;
    let mut archive = PyArchive::open_bytes(&data, password).map_err(err)?;
    archive.extract_with_policy(output_dir, &policy)
}

fn infer_codec_from_path(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    for (suffix, codec) in [
        (".gz", "gzip"),
        (".gzip", "gzip"),
        (".bz2", "bzip2"),
        (".xz", "xz"),
        (".lzma", "lzma-alone"),
        (".lz", "lzip"),
        (".zst", "zstd"),
        (".zstd", "zstd"),
        (".br", "brotli"),
        (".lz4", "lz4"),
        (".snappy", "snappy"),
        (".zz", "snappy"),
        (".flac", "flac"),
    ] {
        if lower.ends_with(suffix) {
            return Some(codec);
        }
    }
    None
}

fn basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string())
}

fn default_stream_level(codec: &str, level: Option<u8>) -> u8 {
    level.unwrap_or_else(|| crate::core_api::default_level(codec))
}

/// Stream a single file through a codec with native streaming support.
/// Returns `Ok(false)` when the codec has no matching streaming wire path
/// and the caller should use the one-shot codec API.
fn stream_compress_codec(
    input_path: &str,
    output_path: &str,
    codec: &str,
    level: Option<u8>,
) -> Result<bool, String> {
    let name = codec.to_ascii_lowercase();
    match name.as_str() {
        "gzip" => {
            let staged = StagedFile::new(output_path);
            let opts = omnizip::archive_core::formats::gzip::GzipOptions {
                level: default_stream_level("gzip", level).min(9),
                ..Default::default()
            };
            let mut writer =
                omnizip::archive_core::formats::gzip::GzipWriter::new(staged.create()?, &opts);
            let mut input = open_input(Path::new(input_path))?;
            copy_stream(&mut input, &mut writer)?;
            drop(
                writer
                    .finish()
                    .map_err(|e| format!("cannot write {output_path}: {e}"))?,
            );
            staged.commit()?;
            Ok(true)
        }
        "deflate" => {
            use omnizip::libdeflate::deflate_dynamic::DeflateStreamingEncoder;
            let staged = StagedFile::new(output_path);
            let mut out = staged.create()?;
            let mut encoder =
                DeflateStreamingEncoder::with_level(default_stream_level("deflate", level));
            let mut input = open_input(Path::new(input_path))?;
            let mut buf = vec![0u8; STREAM_COPY_BUFFER];
            loop {
                let n = input
                    .read(&mut buf)
                    .map_err(|e| format!("cannot read {input_path}: {e}"))?;
                if n == 0 {
                    break;
                }
                let chunk = encoder.write(&buf[..n]);
                out.write_all(&chunk)
                    .map_err(|e| format!("cannot write {output_path}: {e}"))?;
            }
            let tail = encoder.finish().map_err(|e| e.to_string())?;
            out.write_all(&tail)
                .map_err(|e| format!("cannot write {output_path}: {e}"))?;
            out.flush()
                .map_err(|e| format!("cannot write {output_path}: {e}"))?;
            drop(out);
            staged.commit()?;
            Ok(true)
        }
        "zstd" | "bzip2" => {
            let staged = StagedFile::new(output_path);
            let cl = CompressionLevel::new(default_stream_level(&name, level));
            let encoder = if name == "zstd" {
                omnizip::zstd::codec::streaming_encoder(cl, STREAM_ENCODER_CHUNK)
            } else {
                omnizip::bzip2::codec::streaming_encoder(cl, STREAM_ENCODER_CHUNK)
            };
            let mut writer = ChunkedStreamWriter::new(staged.create()?, encoder);
            let mut input = open_input(Path::new(input_path))?;
            copy_stream(&mut input, &mut writer)?;
            drop(writer.finish()?);
            staged.commit()?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Stream a single file into a zip or tar container (entry name = input
/// basename). Returns `Ok(false)` for container formats without a
/// streaming writer.
fn stream_compress_container(
    input_path: &str,
    output_path: &str,
    format: &str,
) -> Result<bool, String> {
    let opts = WriteOptions::deterministic();
    let path = Path::new(input_path);
    let name = basename(input_path);
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot stat {}: {e}", path.display()))?
        .len();
    match format.to_ascii_lowercase().as_str() {
        "zip" => {
            let staged = StagedFile::new(output_path);
            let mut writer = omnizip::zip::ZipStreamWriter::new(staged.create()?);
            add_zip_stream_sized(&mut writer, path, &name, size, &opts)?;
            writer.finish().map_err(|e| e.to_string())?;
            drop(writer);
            staged.commit()?;
            Ok(true)
        }
        "tar" => {
            let staged = StagedFile::new(output_path);
            let mut writer = omnizip::tar::TarStreamWriter::new(staged.create()?);
            add_tar_stream_sized(&mut writer, path, &name, size, &opts)?;
            writer.finish().map_err(|e| e.to_string())?;
            drop(writer);
            staged.commit()?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Walk `dir` in deterministic sorted order, streaming regular files (not
/// symlinks, matching the previous in-memory walk) to `visitor` as
/// `(path, relative_name, size)` without buffering their contents.
/// `exclude` (a canonical path) skips the staged output file when the
/// destination lies inside the directory being archived.
fn walk_dir_stream<F>(
    base: &Path,
    dir: &Path,
    exclude: Option<&Path>,
    visitor: &mut F,
) -> Result<(), String>
where
    F: FnMut(&Path, &str, u64) -> Result<(), String>,
{
    let mut children: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read directory {}: {e}", dir.display()))?
        .flatten()
        .collect();
    children.sort_by_key(|e| e.file_name());
    for child in children {
        let path = child.path();
        if let Some(excl) = exclude {
            if path.file_name() == excl.file_name()
                && (path == excl || std::fs::canonicalize(&path).is_ok_and(|p| p == excl))
            {
                continue;
            }
        }
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
        if meta.is_dir() {
            walk_dir_stream(base, &path, exclude, visitor)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            visitor(&path, &rel, meta.len())?;
        }
    }
    Ok(())
}

fn add_tar_stream_sized<W: Write>(
    writer: &mut omnizip::tar::TarStreamWriter<W>,
    path: &Path,
    name: &str,
    size: u64,
    opts: &WriteOptions,
) -> Result<(), String> {
    let entry = NewEntry::file(name, opts);
    let mut file = open_input(path)?;
    writer
        .add_file_stream(&entry, size, &mut file, opts)
        .map_err(|e| e.to_string())
}

fn add_zip_stream_sized<W: Write + io::Seek>(
    writer: &mut omnizip::zip::ZipStreamWriter<W>,
    path: &Path,
    name: &str,
    size: u64,
    opts: &WriteOptions,
) -> Result<(), String> {
    let entry = NewEntry::file(name, opts);
    let mut file = open_input(path)?;
    writer
        .add_file_stream(&entry, size, &mut file, opts)
        .map_err(|e| e.to_string())
}

/// Stream a directory tree into a zip, tar, tar.gz or tar.bz2 archive.
/// Returns `Ok(false)` for formats without a streaming writer.
fn stream_directory_archive(base: &Path, output_path: &str, format: &str) -> Result<bool, String> {
    let opts = WriteOptions::deterministic();
    match format.to_ascii_lowercase().as_str() {
        "zip" => {
            let staged = StagedFile::new(output_path);
            let mut writer = omnizip::zip::ZipStreamWriter::new(staged.create()?);
            let exclude = std::fs::canonicalize(staged.temp_path()).ok();
            walk_dir_stream(base, base, exclude.as_deref(), &mut |path, rel, size| {
                add_zip_stream_sized(&mut writer, path, rel, size, &opts)
            })?;
            writer.finish().map_err(|e| e.to_string())?;
            drop(writer);
            staged.commit()?;
            Ok(true)
        }
        "tar" => {
            let staged = StagedFile::new(output_path);
            let mut writer = omnizip::tar::TarStreamWriter::new(staged.create()?);
            let exclude = std::fs::canonicalize(staged.temp_path()).ok();
            walk_dir_stream(base, base, exclude.as_deref(), &mut |path, rel, size| {
                add_tar_stream_sized(&mut writer, path, rel, size, &opts)
            })?;
            writer.finish().map_err(|e| e.to_string())?;
            drop(writer);
            staged.commit()?;
            Ok(true)
        }
        "tar.gz" => {
            let staged = StagedFile::new(output_path);
            let gz = omnizip::archive_core::formats::gzip::GzipWriter::new(
                staged.create()?,
                &omnizip::archive_core::formats::gzip::GzipOptions::default(),
            );
            let mut writer = omnizip::tar::TarStreamWriter::new(gz);
            let exclude = std::fs::canonicalize(staged.temp_path()).ok();
            walk_dir_stream(base, base, exclude.as_deref(), &mut |path, rel, size| {
                add_tar_stream_sized(&mut writer, path, rel, size, &opts)
            })?;
            writer.finish().map_err(|e| e.to_string())?;
            let gz = writer.into_inner();
            drop(
                gz.finish()
                    .map_err(|e| format!("cannot write {output_path}: {e}"))?,
            );
            staged.commit()?;
            Ok(true)
        }
        "tar.bz2" => {
            let staged = StagedFile::new(output_path);
            let encoder = omnizip::bzip2::codec::streaming_encoder(
                CompressionLevel::default(),
                STREAM_ENCODER_CHUNK,
            );
            let sink = ChunkedStreamWriter::new(staged.create()?, encoder);
            let mut writer = omnizip::tar::TarStreamWriter::new(sink);
            let exclude = std::fs::canonicalize(staged.temp_path()).ok();
            walk_dir_stream(base, base, exclude.as_deref(), &mut |path, rel, size| {
                add_tar_stream_sized(&mut writer, path, rel, size, &opts)
            })?;
            writer.finish().map_err(|e| e.to_string())?;
            let sink = writer.into_inner();
            drop(sink.finish()?);
            staged.commit()?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Decompress a single-file stream through a codec with native streaming
/// support. Returns `Ok(false)` for one-shot-only codecs.
fn stream_decompress_codec(
    input_path: &str,
    output_path: &str,
    codec: &str,
) -> Result<bool, String> {
    let name = codec.to_ascii_lowercase();
    match name.as_str() {
        "gzip" => {
            let input = open_input(Path::new(input_path))?;
            let mut reader = omnizip::archive_core::formats::gzip::gzip_reader(
                ChunkCapReader::new(input, GZIP_INPUT_CHUNK),
            );
            stream_decode_to_file(output_path, &mut reader)?;
            Ok(true)
        }
        "bzip2" => {
            let input = open_input(Path::new(input_path))?;
            let mut reader = omnizip::bzip2::Bz2Reader::new(input);
            stream_decode_to_file(output_path, &mut reader)?;
            Ok(true)
        }
        "zstd" => {
            let input = open_input(Path::new(input_path))?;
            let mut reader = omnizip::zstd::zstd_reader(input);
            stream_decode_to_file(output_path, &mut reader)?;
            Ok(true)
        }
        "deflate" => {
            let input = open_input(Path::new(input_path))?;
            let mut reader = omnizip::libdeflate::raw_deflate_reader(input);
            stream_decode_to_file(output_path, &mut reader)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn stream_decode_to_file<R: Read>(output_path: &str, reader: &mut R) -> Result<(), String> {
    let staged = StagedFile::new(output_path);
    let mut out = staged.create()?;
    copy_stream(reader, &mut out)?;
    out.flush()
        .map_err(|e| format!("cannot write {output_path}: {e}"))?;
    drop(out);
    staged.commit()
}

/// Compress a single file. With `codec = None`, the codec or archive
/// format is inferred from `output_path`.
///
/// gzip, deflate, zstd, bzip2, zip and tar stream directly from the input
/// file to the output file with bounded memory; other codecs and
/// containers use the one-shot path (see README memory contract).
#[pyfunction]
#[pyo3(signature = (input_path, output_path, codec = None, level = None))]
pub fn compress_file(
    input_path: &str,
    output_path: &str,
    codec: Option<&str>,
    level: Option<u8>,
) -> PyResult<String> {
    if let Some(codec) = codec {
        let normalized = codec.to_ascii_lowercase();
        if stream_compress_codec(input_path, output_path, &normalized, level).map_err(err)? {
            return Ok(output_path.to_string());
        }
        let data =
            std::fs::read(input_path).map_err(|e| err(format!("cannot read {input_path}: {e}")))?;
        let out = crate::core_api::compress_inner(&data, &normalized, level).map_err(err)?;
        std::fs::write(output_path, out)
            .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
        return Ok(output_path.to_string());
    }
    if let Some(codec) = infer_codec_from_path(output_path) {
        if stream_compress_codec(input_path, output_path, codec, level).map_err(err)? {
            return Ok(output_path.to_string());
        }
        let data =
            std::fs::read(input_path).map_err(|e| err(format!("cannot read {input_path}: {e}")))?;
        let out = crate::core_api::compress_inner(&data, codec, level).map_err(err)?;
        std::fs::write(output_path, out)
            .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
        return Ok(output_path.to_string());
    }
    let fmt = infer_archive_format(output_path, None);
    if stream_compress_container(input_path, output_path, &fmt).map_err(err)? {
        return Ok(output_path.to_string());
    }
    let data =
        std::fs::read(input_path).map_err(|e| err(format!("cannot read {input_path}: {e}")))?;
    let entries = vec![(basename(input_path), data)];
    let out = build_archive(&entries, &fmt).map_err(err)?;
    std::fs::write(output_path, out)
        .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
    Ok(output_path.to_string())
}

/// Decompress a single-file stream. With `codec = None`, the codec is
/// inferred from the input extension or magic bytes.
///
/// gzip, bzip2, zstd and raw deflate stream directly from the input file
/// to the output file with bounded memory; other codecs use the one-shot
/// path (see README memory contract).
#[pyfunction]
#[pyo3(signature = (input_path, output_path, codec = None))]
pub fn decompress_file(
    input_path: &str,
    output_path: &str,
    codec: Option<&str>,
) -> PyResult<String> {
    let chosen = match codec {
        Some(c) => c.to_ascii_lowercase(),
        None => {
            if let Some(c) = infer_codec_from_path(input_path) {
                c.to_string()
            } else {
                let head = read_head(input_path, DETECT_HEAD_LEN).map_err(err)?;
                crate::core_api::detect_format(&head)
                    .map(str::to_string)
                    .ok_or_else(|| err(format!("cannot infer codec for {input_path}")))?
            }
        }
    };
    if stream_decompress_codec(input_path, output_path, &chosen).map_err(err)? {
        return Ok(output_path.to_string());
    }
    let data =
        std::fs::read(input_path).map_err(|e| err(format!("cannot read {input_path}: {e}")))?;
    let out = crate::core_api::decompress_inner(&data, &chosen, None).map_err(err)?;
    std::fs::write(output_path, out)
        .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
    Ok(output_path.to_string())
}

fn walk_dir(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let mut children: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read directory {}: {e}", dir.display()))?
        .flatten()
        .collect();
    children.sort_by_key(|e| e.file_name());
    for child in children {
        let path = child.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
        if meta.is_dir() {
            walk_dir(base, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let data =
                std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            out.push((rel, data));
        }
    }
    Ok(())
}

/// Create an archive from a directory tree.
///
/// zip, tar, tar.gz and tar.bz2 stream each file through
/// `ZipStreamWriter` / `TarStreamWriter` (with the streaming gzip / bzip2
/// encoders) directly to the output file; other formats build the archive
/// in memory (see README memory contract).
#[pyfunction]
#[pyo3(signature = (input_dir, output_path, format = None))]
pub fn compress_directory(
    input_dir: &str,
    output_path: &str,
    format: Option<&str>,
) -> PyResult<String> {
    let base = Path::new(input_dir);
    if !base.is_dir() {
        return Err(err(format!("not a directory: {input_dir}")));
    }
    let fmt = infer_archive_format(output_path, format);
    if stream_directory_archive(base, output_path, &fmt).map_err(err)? {
        return Ok(output_path.to_string());
    }
    let mut entries = Vec::new();
    walk_dir(base, base, &mut entries).map_err(err)?;
    let bytes = build_archive(&entries, &fmt).map_err(err)?;
    std::fs::write(output_path, bytes)
        .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
    Ok(output_path.to_string())
}

fn chunked_codec(codec: &str) -> Option<Box<dyn Codec>> {
    match codec.to_ascii_lowercase().as_str() {
        "zstd" => Some(Box::new(omnizip::zstd::ZstdCodec)),
        "bzip2" => Some(Box::new(omnizip::bzip2::Bzip2Codec)),
        "lzma" | "xz" => Some(Box::new(omnizip::lzma::LzmaCodec)),
        "zlib" | "libdeflate" => Some(Box::new(omnizip::libdeflate::LibdeflateCodec::new())),
        "deflate64" => Some(Box::new(omnizip::deflate64::Deflate64Codec)),
        "brotli" => Some(Box::new(omnizip::brotli::BrotliCodec::new())),
        "lz4" => Some(Box::new(omnizip::lz4::Lz4FastCodec)),
        "lz4hc" | "lz4-hc" => Some(Box::new(omnizip::lz4::Lz4HcCodec)),
        "snappy" => Some(Box::new(omnizip::snappy::SnappyCodec)),
        "ppmd7" => Some(Box::new(omnizip::ppmd::ppmd7::Ppmd7Codec::new())),
        "ppmd8" => Some(Box::new(omnizip::ppmd::ppmd8::Ppmd8Codec::new())),
        "zpaq" => Some(Box::new(omnizip::zpaq::ZpaqCodec)),
        "glza" => Some(Box::new(omnizip::glza::GlzaCodec)),
        "fsst" => Some(Box::new(omnizip::fsst::FsstCodec)),
        "ricepp" => Some(Box::new(omnizip::ricepp::RiceppCodec::new())),
        "blosc" => Some(Box::new(omnizip::blosc::BloscCodec::new())),
        "flac" => Some(Box::new(omnizip::flac::FlacCodec::new())),
        _ => None,
    }
}

/// Canonical chunked-API codec name for an `OZCK` header wire id.
fn chunked_codec_name(wire: CodecId) -> Option<&'static str> {
    match wire.as_u16() {
        0x0001 => Some("lz4"),
        0x0002 => Some("zstd"),
        0x0003 => Some("lzma"),
        0x0004 => Some("brotli"),
        0x0005 => Some("libdeflate"),
        0x0006 => Some("deflate64"),
        0x0007 => Some("bzip2"),
        0x0008 => Some("ppmd7"),
        0x0009 => Some("ppmd8"),
        0x000A => Some("snappy"),
        0x000C => Some("lz4hc"),
        0x0010 => Some("fsst"),
        0x0011 => Some("ricepp"),
        0x0012 => Some("flac"),
        0x0013 => Some("blosc"),
        0x0014 => Some("glza"),
        0x0015 => Some("zpaq"),
        _ => None,
    }
}

fn chunked_options(
    codec: &str,
    level: Option<u8>,
    chunk_size: Option<usize>,
    memory_budget: Option<usize>,
    spill_to_disk: bool,
) -> ChunkedFileOptions {
    let lvl = level.unwrap_or_else(|| crate::core_api::default_level(codec));
    let mut options = ChunkedFileOptions::new(CompressionLevel::new(lvl));
    if let Some(size) = chunk_size {
        options = options.with_chunk_size(size);
    }
    if let Some(budget) = memory_budget {
        options = options.with_memory_budget(budget);
    }
    options.with_strategy(if spill_to_disk {
        SpillStrategy::Disk
    } else {
        SpillStrategy::Error
    })
}

fn chunked_stats(py: Python<'_>, stats: &ChunkedFileStats) -> PyResult<Py<PyAny>> {
    let d = PyDict::new(py);
    d.set_item("chunks", stats.chunks)?;
    d.set_item("input_bytes", stats.input_bytes)?;
    d.set_item("output_bytes", stats.output_bytes)?;
    d.set_item("plaintext_bytes", stats.plaintext_bytes)?;
    d.set_item("compressed_payload_bytes", stats.compressed_payload_bytes)?;
    d.set_item("spilled_chunks", stats.spilled_chunks)?;
    d.set_item("peak_memory_bytes", stats.peak_memory_bytes)?;
    Ok(d.into_any().unbind())
}

fn chunked_unknown_codec_error(name: &str) -> String {
    format!(
        "unknown chunked codec '{name}' (available: {})",
        CHUNKED_CODECS.join(", ")
    )
}

fn read_chunked_codec_name(input_path: &str) -> Result<String, String> {
    let mut file = open_input(Path::new(input_path))?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header)
        .map_err(|e| format!("cannot read chunked header from {input_path}: {e}"))?;
    if &header[0..4] != b"OZCK" {
        return Err(format!("{input_path} is not an OZCK chunked file"));
    }
    if header[4] != 1 {
        return Err(format!("unsupported OZCK version {}", header[4]));
    }
    let id = u16::from_le_bytes([header[5], header[6]]);
    chunked_codec_name(CodecId::new(id))
        .map(str::to_string)
        .ok_or_else(|| format!("unsupported OZCK codec wire id 0x{id:04X}"))
}

/// Compress a file to the engine's `OZCK` chunked format with an explicit
/// memory budget (default 256 MiB, 64 MiB logical chunks) and disk spill.
/// Returns a statistics dict (including `peak_memory_bytes`).
#[pyfunction]
#[pyo3(signature = (
    input_path,
    output_path,
    codec = "zstd",
    level = None,
    chunk_size = None,
    memory_budget = None,
    spill_to_disk = true
))]
#[allow(clippy::too_many_arguments)]
pub fn compress_file_chunked(
    py: Python<'_>,
    input_path: &str,
    output_path: &str,
    codec: &str,
    level: Option<u8>,
    chunk_size: Option<usize>,
    memory_budget: Option<usize>,
    spill_to_disk: bool,
) -> PyResult<Py<PyAny>> {
    let codec_obj = chunked_codec(codec).ok_or_else(|| err(chunked_unknown_codec_error(codec)))?;
    let options = chunked_options(codec, level, chunk_size, memory_budget, spill_to_disk);
    let staged = StagedFile::new(output_path);
    let stats = chunked::compress_file(
        codec_obj.as_ref(),
        Path::new(input_path),
        staged.temp_path(),
        &options,
    )
    .map_err(err)?;
    staged.commit().map_err(err)?;
    chunked_stats(py, &stats)
}

/// Decompress an `OZCK` chunked file with an explicit memory budget.
/// With `codec = None` the codec is read from the file's `OZCK` header.
/// Returns a statistics dict (including `peak_memory_bytes`).
#[pyfunction]
#[pyo3(signature = (
    input_path,
    output_path,
    codec = None,
    chunk_size = None,
    memory_budget = None,
    spill_to_disk = true
))]
#[allow(clippy::too_many_arguments)]
pub fn decompress_file_chunked(
    py: Python<'_>,
    input_path: &str,
    output_path: &str,
    codec: Option<&str>,
    chunk_size: Option<usize>,
    memory_budget: Option<usize>,
    spill_to_disk: bool,
) -> PyResult<Py<PyAny>> {
    let chosen = match codec {
        Some(c) => c.to_ascii_lowercase(),
        None => read_chunked_codec_name(input_path).map_err(err)?,
    };
    let codec_obj =
        chunked_codec(&chosen).ok_or_else(|| err(chunked_unknown_codec_error(&chosen)))?;
    let options = chunked_options(&chosen, None, chunk_size, memory_budget, spill_to_disk);
    let staged = StagedFile::new(output_path);
    let stats = chunked::decompress_file(
        codec_obj.as_ref(),
        Path::new(input_path),
        staged.temp_path(),
        &options,
    )
    .map_err(err)?;
    staged.commit().map_err(err)?;
    chunked_stats(py, &stats)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyArchive>()?;
    m.add_function(wrap_pyfunction!(create_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(create_archive, m)?)?;
    m.add_function(wrap_pyfunction!(list_archive, m)?)?;
    m.add_function(wrap_pyfunction!(read_from_archive, m)?)?;
    m.add_function(wrap_pyfunction!(extract_archive, m)?)?;
    m.add_function(wrap_pyfunction!(compress_file, m)?)?;
    m.add_function(wrap_pyfunction!(decompress_file, m)?)?;
    m.add_function(wrap_pyfunction!(compress_directory, m)?)?;
    m.add_function(wrap_pyfunction!(compress_file_chunked, m)?)?;
    m.add_function(wrap_pyfunction!(decompress_file_chunked, m)?)?;
    // Keep unused imports referenced (PyList is used via generic iteration
    // in some PyO3 versions; tuple/list types are imported for downcasts).
    let _ = std::mem::size_of::<PyList>();
    Ok(())
}
