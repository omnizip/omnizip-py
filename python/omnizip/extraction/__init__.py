"""Single-level and recursive archive extraction."""

from omnizip._native import (
    extraction_detect as detect,
    extraction_extract as extract,
    extraction_extract_recursive as extract_recursive,
)

__all__ = ["detect", "extract", "extract_recursive"]
