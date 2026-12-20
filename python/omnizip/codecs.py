"""Codec helpers — compression and decompression over the omnizip codecs."""

from omnizip._native import (
    compress,
    decompress,
    detect_format as detect,
    list_codecs,
)

__all__ = ["compress", "decompress", "detect", "list_codecs"]
