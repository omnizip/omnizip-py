"""Archive helpers — read, extract, list, and create archives."""

from omnizip._native import (
    Archive,
    compress_directory,
    compress_file,
    compress_file_chunked,
    create_archive,
    create_bytes,
    decompress_file,
    decompress_file_chunked,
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
    "compress_file_chunked",
    "create_archive",
    "create_bytes",
    "decompress_file",
    "decompress_file_chunked",
    "detect",
    "extract_archive",
    "list_archive",
    "list_formats",
    "read_from_archive",
]
