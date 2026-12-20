"""Omnizip — compression codecs, archive containers, Microsoft formats, and
nested-archive extraction backed by the Rust engine.

Top-level API:

- ``compress(data, codec="zstd", level=None)`` / ``decompress(data, codec="zstd")``
- ``Archive.open(path)`` / ``Archive.from_bytes(data)``, ``list_archive``,
  ``extract_archive``, ``read_from_archive``, ``create_archive``, ``create_bytes``
- ``compress_file``, ``decompress_file``, ``compress_directory``
- ``detect(data)``, ``list_codecs()``, ``list_formats()``

Submodules:

- ``omnizip.codecs`` — codec helpers
- ``omnizip.archive`` — archive helpers and ``Archive``
- ``omnizip.cabriolet`` — Microsoft formats: CAB (none / MSZIP / LZX /
  Quantum / LZSS), CHM, HLP, LIT, KWAJ, SZDD, OAB, InstallShield
- ``omnizip.excavate`` — single-level and recursive nested-archive
  extraction (zip, tar, gzip, xz, cpio, rpm, xar, OLE, CAB, 7z)
"""

from omnizip import archive, cabriolet, codecs, excavate
from omnizip._native import (
    Archive,
    compress,
    compress_directory,
    compress_file,
    create_archive,
    create_bytes,
    decompress,
    decompress_file,
    detect_format,
    extract_archive,
    list_archive,
    list_codecs,
    list_formats,
    read_from_archive,
)

detect = detect_format

__all__ = [
    "Archive",
    "archive",
    "cabriolet",
    "codecs",
    "compress",
    "compress_directory",
    "compress_file",
    "create_archive",
    "create_bytes",
    "decompress",
    "decompress_file",
    "detect",
    "detect_format",
    "excavate",
    "extract_archive",
    "list_archive",
    "list_codecs",
    "list_formats",
    "read_from_archive",
]
