//! Core omnizip codec API for Python: `compress`, `decompress`, codec
//! detection, and listing. Wraps the omnizip-rs codec crates.

use omnizip::codecs::{Codec, CompressionLevel};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

pub const CODECS: &[&str] = &[
    "brotli",
    "bzip2",
    "deflate",
    "deflate64",
    "flac",
    "fsst",
    "glza",
    "gzip",
    "lz4",
    "lz4hc",
    "lzma",
    "lzma-alone",
    "libdeflate",
    "lzip",
    "ppmd7",
    "ppmd8",
    "ricepp",
    "snappy",
    "xz",
    "blosc",
    "zpaq",
    "zlib",
    "zstd",
];

fn err(msg: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(msg.to_string())
}

fn normalize(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// Default balanced level for a codec.
pub(crate) fn default_level(name: &str) -> u8 {
    match name {
        "zstd" => 3,
        "brotli" => 6,
        "zpaq" => 3,
        _ => 6,
    }
}

pub(crate) fn compress_inner(
    data: &[u8],
    codec: &str,
    level: Option<u8>,
) -> Result<Vec<u8>, String> {
    let name = normalize(codec);
    let lvl = level.unwrap_or_else(|| default_level(&name));
    let cl = CompressionLevel::new(lvl);
    let map = |e: omnizip::codecs::OmnizipError| e.to_string();
    match name.as_str() {
        "zstd" => omnizip::zstd::ZstdCodec.compress(data, cl).map_err(map),
        "bzip2" => omnizip::bzip2::Bzip2Codec.compress(data, cl).map_err(map),
        "lzma" | "xz" => omnizip::lzma::LzmaCodec.compress(data, cl).map_err(map),
        "lzma-alone" => {
            let dict_size = [
                1 << 16,
                1 << 20,
                1 << 21,
                1 << 22,
                1 << 22,
                1 << 23,
                1 << 23,
                1 << 24,
                1 << 25,
                1 << 26,
            ][usize::from(lvl.min(9))];
            let opts = omnizip::lzma::LzmaOptions {
                dict_size,
                use_optimal_parser: lvl >= 6,
                ..Default::default()
            };
            omnizip::lzma::lzma_alone_compress_with_options(data, &opts).map_err(|e| e.to_string())
        }
        "lzip" => omnizip::lzma::lzip_compress(data).map_err(|e| e.to_string()),
        "deflate" => omnizip::libdeflate::compress_raw(data, lvl).map_err(map),
        "zlib" | "libdeflate" => omnizip::libdeflate::LibdeflateCodec::new()
            .compress(data, cl)
            .map_err(map),
        "deflate64" => omnizip::deflate64::Deflate64Codec
            .compress(data, cl)
            .map_err(map),
        "gzip" => {
            let opts = omnizip::archive_core::formats::gzip::GzipOptions {
                level: lvl.min(9),
                ..Default::default()
            };
            omnizip::archive_core::formats::gzip::compress(data, &opts).map_err(|e| e.to_string())
        }
        "brotli" => omnizip::brotli::BrotliCodec::new()
            .compress(data, cl)
            .map_err(map),
        "lz4" => omnizip::lz4::Lz4FastCodec.compress(data, cl).map_err(map),
        "lz4hc" | "lz4-hc" => omnizip::lz4::Lz4HcCodec.compress(data, cl).map_err(map),
        "snappy" => omnizip::snappy::SnappyCodec.compress(data, cl).map_err(map),
        "ppmd7" => omnizip::ppmd::ppmd7::Ppmd7Codec::new()
            .compress(data, cl)
            .map_err(map),
        "ppmd8" => omnizip::ppmd::ppmd8::Ppmd8Codec::new()
            .compress(data, cl)
            .map_err(map),
        "zpaq" => omnizip::zpaq::ZpaqCodec.compress(data, cl).map_err(map),
        "glza" => omnizip::glza::GlzaCodec.compress(data, cl).map_err(map),
        "fsst" => omnizip::fsst::FsstCodec.compress(data, cl).map_err(map),
        "ricepp" => omnizip::ricepp::RiceppCodec::new()
            .compress(data, cl)
            .map_err(map),
        "blosc" => omnizip::blosc::BloscCodec::new()
            .compress(data, cl)
            .map_err(map),
        "flac" => omnizip::flac::FlacCodec::new()
            .compress(data, cl)
            .map_err(map),
        other => Err(format!(
            "unknown codec '{other}' (available: {})",
            CODECS.join(", ")
        )),
    }
}

pub(crate) fn decompress_inner(
    data: &[u8],
    codec: &str,
    expected: Option<usize>,
) -> Result<Vec<u8>, String> {
    let name = normalize(codec);
    let out = match name.as_str() {
        "zstd" => omnizip::zstd::decompress(data, u32::MAX).map_err(|e| e.to_string())?,
        "bzip2" => {
            // Stream-decode so concatenated multi-stream bzip2 output from
            // the engine's bounded streaming encoder (and from `pbzip2`)
            // decodes in the bytes API as well.
            use std::io::Read;
            let mut reader = omnizip::bzip2::Bz2Reader::new(std::io::Cursor::new(data));
            let mut out = Vec::new();
            reader.read_to_end(&mut out).map_err(|e| e.to_string())?;
            out
        }
        "lzma" | "xz" => omnizip::lzma::xz_decompress(data).map_err(|e| e.to_string())?,
        "lzma-alone" => omnizip::lzma::lzma_alone_decompress(data).map_err(|e| e.to_string())?,
        "lzip" => omnizip::lzma::lzip_decompress(data).map_err(|e| e.to_string())?,
        "deflate" => {
            omnizip::libdeflate::decompress_raw_unknown_len(data).map_err(|e| e.to_string())?
        }
        "zlib" | "libdeflate" => {
            omnizip::libdeflate::decompress_zlib_unknown_len(data).map_err(|e| e.to_string())?
        }
        "deflate64" => {
            let want = expected
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(u32::MAX);
            omnizip::deflate64::Deflate64Codec
                .decompress(data, want)
                .map_err(|e| e.to_string())?
        }
        "gzip" => {
            omnizip::archive_core::formats::gzip::decompress(data).map_err(|e| e.to_string())?
        }
        "brotli" => omnizip::brotli::decoder::decode(data).map_err(|e| e.to_string())?,
        "lz4" | "lz4hc" | "lz4-hc" => {
            let want = match expected {
                Some(n) => n,
                None if data.len() >= 4 => {
                    u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize
                }
                None => return Err("lz4 stream too short to read length prefix".to_string()),
            };
            let want_u32 = u32::try_from(want).map_err(|_| "lz4 expected size exceeds u32")?;
            if name == "lz4" {
                omnizip::lz4::Lz4FastCodec
                    .decompress(data, want_u32)
                    .map_err(|e| e.to_string())?
            } else {
                omnizip::lz4::Lz4HcCodec
                    .decompress(data, want_u32)
                    .map_err(|e| e.to_string())?
            }
        }
        "snappy" => omnizip::snappy::codec::decode(data).map_err(|e| e.to_string())?,
        "ppmd7" | "ppmd8" => {
            // PPMd7's 14-byte container (7-Zip-compatible header) is
            // magic + order + arena size (u32 LE) + uncompressed size
            // (u32 LE): the size is at bytes 10..14. PPMd8's container
            // keeps the uncompressed size at bytes 6..10.
            if name == "ppmd7" {
                if data.len() < 14 {
                    return Err("ppmd7 container too short (need at least 14 bytes)".to_string());
                }
                let want = u32::from_le_bytes([data[10], data[11], data[12], data[13]]);
                omnizip::ppmd::ppmd7::Ppmd7Codec::new()
                    .decompress(data, want)
                    .map_err(|e| e.to_string())?
            } else {
                if data.len() < 10 {
                    return Err("ppmd8 container too short (need at least 10 bytes)".to_string());
                }
                let want = u32::from_le_bytes([data[6], data[7], data[8], data[9]]);
                omnizip::ppmd::ppmd8::Ppmd8Codec::new()
                    .decompress(data, want)
                    .map_err(|e| e.to_string())?
            }
        }
        "zpaq" => omnizip::zpaq::decompress(data).map_err(|e| e.to_string())?,
        "glza" => omnizip::glza::decompress(data).map_err(|e| e.to_string())?,
        "fsst" => omnizip::fsst::decompress(data).map_err(|e| e.to_string())?,
        "ricepp" => omnizip::ricepp::decompress(data).map_err(|e| e.to_string())?,
        "blosc" => omnizip::blosc::decompress(data).map_err(|e| e.to_string())?,
        "flac" => omnizip::flac::decompress(data).map_err(|e| e.to_string())?,
        other => {
            return Err(format!(
                "unknown codec '{other}' (available: {})",
                CODECS.join(", ")
            ))
        }
    };
    if let Some(want) = expected {
        if out.len() != want {
            return Err(format!(
                "decompressed size mismatch: expected {want}, got {}",
                out.len()
            ));
        }
    }
    Ok(out)
}

/// Compress `data` using the named codec (default ``"zstd"``).
#[pyfunction]
#[pyo3(signature = (data, codec = "zstd", level = None))]
pub fn compress(
    py: Python<'_>,
    data: &[u8],
    codec: &str,
    level: Option<u8>,
) -> PyResult<Py<PyAny>> {
    let out = compress_inner(data, codec, level).map_err(err)?;
    Ok(PyBytes::new(py, &out).into())
}

/// Decompress `data` using the named codec (default ``"zstd"``).
/// `expected_size` is optional; when given, the decoded length is checked.
#[pyfunction]
#[pyo3(signature = (data, codec = "zstd", expected_size = None))]
pub fn decompress(
    py: Python<'_>,
    data: &[u8],
    codec: &str,
    expected_size: Option<usize>,
) -> PyResult<Py<PyAny>> {
    let out = decompress_inner(data, codec, expected_size).map_err(err)?;
    Ok(PyBytes::new(py, &out).into())
}

/// Detect a codec/archive/format name from magic bytes, or `None`.
#[pyfunction]
pub fn detect_format(data: &[u8]) -> Option<&'static str> {
    use omnizip::archive_core::detect::{detect_format as detect_core, FormatKind};
    let known = match detect_core(data) {
        FormatKind::Tar => Some("tar"),
        FormatKind::Zip => Some("zip"),
        FormatKind::Gzip => Some("gzip"),
        FormatKind::Bzip2 => Some("bzip2"),
        FormatKind::Xz => Some("xz"),
        FormatKind::Zstd => Some("zstd"),
        FormatKind::Lz4 => Some("lz4"),
        FormatKind::SevenZip => Some("7z"),
        FormatKind::Rar4 => Some("rar4"),
        FormatKind::Rar5 => Some("rar5"),
        FormatKind::Cpio => Some("cpio"),
        FormatKind::Lzip => Some("lzip"),
        FormatKind::LzmaAlone => Some("lzma-alone"),
        FormatKind::Cab => Some("cab"),
        FormatKind::Chm => Some("chm"),
        FormatKind::Hlp => Some("hlp"),
        FormatKind::Kwaj => Some("kwaj"),
        FormatKind::Szdd => Some("szdd"),
        FormatKind::Lit => Some("lit"),
        FormatKind::Oab => Some("oab"),
        FormatKind::InstallShield => Some("install_shield"),
        FormatKind::Unknown => None,
        _ => None,
    };
    if known.is_some() {
        return known;
    }
    omnizip::extraction::detect_bytes(data)
}

/// Names of codecs accepted by `compress` / `decompress`.
#[pyfunction]
pub fn list_codecs() -> Vec<&'static str> {
    let mut v = CODECS.to_vec();
    v.sort_unstable();
    v
}

/// Names of archive formats accepted by `create_bytes` / `create_archive`.
#[pyfunction]
pub fn list_formats() -> Vec<&'static str> {
    let mut v = vec![
        "zip", "tar", "7z", "cpio", "xar", "iso", "rpm", "ole", "tar.gz",
    ];
    v.sort_unstable();
    v
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compress, m)?)?;
    m.add_function(wrap_pyfunction!(decompress, m)?)?;
    m.add_function(wrap_pyfunction!(detect_format, m)?)?;
    m.add_function(wrap_pyfunction!(list_codecs, m)?)?;
    m.add_function(wrap_pyfunction!(list_formats, m)?)?;
    Ok(())
}
