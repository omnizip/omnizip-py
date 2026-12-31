#!/usr/bin/env python3
"""Free-threaded (cp314t) capability smoke for an installed omnizip wheel.

Run on a free-threaded CPython 3.14+ interpreter with the GIL disabled:

    PYTHON_GIL=0 python3.14t -X gil=0 scripts/free_threaded_smoke.py

Exits non-zero on a GIL-enabled interpreter, if importing omnizip
re-enables the GIL, or on any concurrent round-trip mismatch. This does
not claim published free-threaded wheel support: see README.md and
docs/free-threaded-python.md.
"""

from concurrent.futures import ThreadPoolExecutor
import importlib.metadata
import sys
import sysconfig

CODECS = ("zstd", "xz", "brotli", "gzip", "lz4", "snappy", "deflate")
PAYLOAD = (b"free-threaded omnizip smoke " * 512) + bytes(range(256))
TASKS = 16
WORKERS = min(4, TASKS)


def check_interpreter() -> None:
    if not sysconfig.get_config_var("Py_GIL_DISABLED"):
        raise SystemExit(
            "FAIL: this is not a free-threaded CPython build "
            "(Py_GIL_DISABLED != 1)"
        )
    if hasattr(sys, "_is_gil_enabled") and sys._is_gil_enabled():
        raise SystemExit(
            "FAIL: the GIL is enabled; run with PYTHON_GIL=0 or -X gil=0"
        )


def import_extension():
    import omnizip

    if hasattr(sys, "_is_gil_enabled") and sys._is_gil_enabled():
        raise SystemExit(
            "FAIL: importing omnizip re-enabled the GIL; the module must "
            "declare Py_MOD_GIL_NOT_USED for free-threaded use"
        )
    return omnizip


def roundtrip(omnizip, index: int) -> int:
    data = PAYLOAD + str(index).encode()
    for codec in CODECS:
        blob = omnizip.compress(data, codec, level=3)
        if omnizip.decompress(blob, codec) != data:
            raise AssertionError(f"{codec} round-trip failed for task {index}")
    entries = {"a.txt": data, "n.bin": bytes([index % 256]) * 64}
    archive = omnizip.Archive.from_bytes(omnizip.create_bytes(entries, "zip"))
    if archive.read("a.txt") != data:
        raise AssertionError(f"archive round-trip failed for task {index}")
    return index


def main() -> None:
    check_interpreter()
    omnizip = import_extension()
    with ThreadPoolExecutor(max_workers=WORKERS) as pool:
        results = list(pool.map(lambda i: roundtrip(omnizip, i), range(TASKS)))
    if sorted(results) != list(range(TASKS)):
        raise SystemExit("FAIL: concurrent task results incomplete")
    if hasattr(sys, "_is_gil_enabled") and sys._is_gil_enabled():
        raise SystemExit("FAIL: the GIL was re-enabled during concurrent work")
    version = importlib.metadata.version("omnizip")
    print(
        f"free-threaded smoke ok: omnizip {version}, "
        f"Python {sys.version.split()[0]}, {WORKERS} threads, GIL disabled"
    )


if __name__ == "__main__":
    main()
