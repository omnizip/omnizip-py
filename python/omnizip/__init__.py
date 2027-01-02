"""Omnizip — compression codecs, archive formats, and recursive archive
extraction backed by the Rust engine.

Top-level API:

- ``compress(data, codec="zstd", level=None)`` / ``decompress(data, codec="zstd")``
- ``Archive.open(path)`` / ``Archive.from_bytes(data)``, ``list_archive``,
  ``extract_archive``, ``read_from_archive``, ``create_archive``, ``create_bytes``
- ``compress_file``, ``decompress_file``, ``compress_directory``
- ``compress_file_chunked``, ``decompress_file_chunked`` (OZCK chunked format
  with an explicit memory budget)
- ``detect(data)``, ``list_codecs()``, ``list_formats()``
- ``Cabinet``, ``Chm``, ``Hlp``, ``Lit`` and ``InstallShield`` classes, and
  the ``kwaj_*``, ``szdd_*`` and ``oab_*`` format helpers

Submodules:

- ``omnizip.codecs`` — codec helpers
- ``omnizip.archive`` — archive helpers and ``Archive``
- ``omnizip.extraction`` — the separate single-level and recursive archive
  extraction feature (zip, tar, gzip, xz, cpio, rpm, xar, OLE, CAB, 7z)
"""

from omnizip import archive, codecs, extraction
from omnizip._native import (
    __engine_version__,
    __version__,
    Archive,
    Cabinet,
    Chm,
    Hlp,
    InstallShield,
    Lit,
    compress,
    compress_directory,
    compress_file,
    compress_file_chunked,
    create_archive,
    create_bytes,
    decompress,
    decompress_file,
    decompress_file_chunked,
    detect_format,
    extract_archive,
    list_archive,
    list_codecs,
    list_formats,
    read_from_archive,
    kwaj_extract,
    kwaj_parse,
    oab_decompress_full,
    oab_decompress_incremental,
    szdd_extract,
    szdd_parse,
)

detect = detect_format

__all__ = [
    "Archive",
    "Cabinet",
    "Chm",
    "Hlp",
    "InstallShield",
    "Lit",
    "archive",
    "codecs",
    "compress",
    "compress_directory",
    "compress_file",
    "compress_file_chunked",
    "create_archive",
    "create_bytes",
    "decompress",
    "decompress_file",
    "decompress_file_chunked",
    "detect",
    "detect_format",
    "extract_archive",
    "list_archive",
    "list_codecs",
    "kwaj_extract",
    "kwaj_parse",
    "list_formats",
    "extraction",
    "oab_decompress_full",
    "oab_decompress_incremental",
    "read_from_archive",
    "szdd_extract",
    "szdd_parse",
]
