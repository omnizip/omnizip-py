"""Single-level and recursive nested-archive extraction."""

from omnizip._native import (
    nested_detect as detect,
    nested_extract as extract,
    nested_extract_recursive as extract_recursive,
)

__all__ = ["detect", "extract", "extract_recursive"]
