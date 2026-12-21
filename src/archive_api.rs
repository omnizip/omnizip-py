//! Core omnizip archive API for Python: archive reading/extraction,
//! creation, and file/directory convenience helpers over the
//! omnizip-rs container crates.

use omnizip::archive_core::security::SecurityPolicy;
use omnizip::archive_core::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, EntryKind, NewEntry, WriteOptions,
};
use omnizip::codecs::Codec;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyTuple};
use std::path::Path;

fn err(msg: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(msg.to_string())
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

    /// Extract every entry under `output_dir` using the default
    /// security policy (no path traversal, symlink escapes blocked).
    fn extract(&mut self, output_dir: &str) -> PyResult<Vec<String>> {
        let out = Path::new(output_dir);
        std::fs::create_dir_all(out)
            .map_err(|e| err(format!("cannot create {output_dir}: {e}")))?;
        let policy = SecurityPolicy::default();
        self.reader
            .extract_to(out, &policy)
            .map_err(|e| err(e.to_string()))?;
        Ok(self.entries.iter().map(|e| e.name.clone()).collect())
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

/// Extract an archive file into `output_dir`; returns the entry names.
#[pyfunction]
#[pyo3(signature = (path, output_dir, password = None))]
pub fn extract_archive(
    path: &str,
    output_dir: &str,
    password: Option<&str>,
) -> PyResult<Vec<String>> {
    let data = std::fs::read(path).map_err(|e| err(format!("cannot read {path}: {e}")))?;
    let mut archive = PyArchive::open_bytes(&data, password).map_err(err)?;
    archive.extract(output_dir)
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

/// Compress a single file. With `codec = None`, the codec or archive
/// format is inferred from `output_path`.
#[pyfunction]
#[pyo3(signature = (input_path, output_path, codec = None, level = None))]
pub fn compress_file(
    input_path: &str,
    output_path: &str,
    codec: Option<&str>,
    level: Option<u8>,
) -> PyResult<String> {
    let data =
        std::fs::read(input_path).map_err(|e| err(format!("cannot read {input_path}: {e}")))?;
    let out = if let Some(codec) = codec {
        crate::core_api::compress_inner(&data, codec, level).map_err(err)?
    } else if let Some(c) = infer_codec_from_path(output_path) {
        crate::core_api::compress_inner(&data, c, level).map_err(err)?
    } else {
        let fmt = infer_archive_format(output_path, None);
        let entries = vec![(basename(input_path), data)];
        build_archive(&entries, &fmt).map_err(err)?
    };
    std::fs::write(output_path, out)
        .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
    Ok(output_path.to_string())
}

/// Decompress a single-file stream. With `codec = None`, the codec is
/// inferred from the input extension or magic bytes.
#[pyfunction]
#[pyo3(signature = (input_path, output_path, codec = None))]
pub fn decompress_file(
    input_path: &str,
    output_path: &str,
    codec: Option<&str>,
) -> PyResult<String> {
    let data =
        std::fs::read(input_path).map_err(|e| err(format!("cannot read {input_path}: {e}")))?;
    let chosen = match codec {
        Some(c) => c.to_string(),
        None => infer_codec_from_path(input_path)
            .map(str::to_string)
            .or_else(|| crate::core_api::detect_format(&data).map(str::to_string))
            .ok_or_else(|| err(format!("cannot infer codec for {input_path}")))?,
    };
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
    let mut entries = Vec::new();
    walk_dir(base, base, &mut entries).map_err(err)?;
    let fmt = infer_archive_format(output_path, format);
    let bytes = build_archive(&entries, &fmt).map_err(err)?;
    std::fs::write(output_path, bytes)
        .map_err(|e| err(format!("cannot write {output_path}: {e}")))?;
    Ok(output_path.to_string())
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
    // Keep unused imports referenced (PyList is used via generic iteration
    // in some PyO3 versions; tuple/list types are imported for downcasts).
    let _ = std::mem::size_of::<PyList>();
    Ok(())
}
