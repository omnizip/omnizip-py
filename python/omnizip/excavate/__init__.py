"""Single-level and recursive nested-archive extraction."""

from omnizip._native import (
    excavate_detect as detect,
    excavate_extract as extract,
    excavate_extract_recursive as extract_recursive,
)

__all__ = ["detect", "extract", "extract_recursive"]
