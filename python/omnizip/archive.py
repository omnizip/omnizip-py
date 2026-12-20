"""Archive helpers — read, extract, list, and create archives."""

from omnizip._native import (
    Archive,
    compress_directory,
    compress_file,
    create_archive,
    create_bytes,
    decompress_file,
    detect_format as detect,
    extract_archive,
    list_archive,
    list_formats,
    read_from_archive,
)

__all__ = [
    "Archive",
    "compress_directory",
    "compress_file",
    "create_archive",
    "create_bytes",
    "decompress_file",
    "detect",
    "extract_archive",
    "list_archive",
    "list_formats",
    "read_from_archive",
]
