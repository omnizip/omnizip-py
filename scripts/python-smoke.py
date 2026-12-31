#!/usr/bin/env python3
"""Smoke test for the raw `cargo build` extension (no wheel needed).

The workflow copies the cdylib next to this script as `omnizip_py.so`:

    cargo build --features extension-module
    python3 scripts/python-smoke.py [fixtures-dir]
"""

import pathlib
import shutil
import sys

here = pathlib.Path(__file__).resolve().parent
root = here.parent
ext = here
built = [p for p in root.glob("target/debug/libomnizip_py.*") if p.suffix in (".dylib", ".so")]
if built:
    # Python's import suffix is .so on both Linux and macOS.
    shutil.copy(built[0], ext / "omnizip_py.so")
sys.path.insert(0, str(ext))
import omnizip_py  # noqa: E402

fixtures = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else root / "fixtures"

data = (fixtures / "simple_none.cab").read_bytes()
cab = omnizip_py.Cabinet.parse(data)
files = cab.files()
assert files, "no files listed"
assert cab.folders(), "no folders listed"
content = cab.extract_file(0)
assert content, "extract_file empty"
assert cab.extract_by_name(files[0][0]) == content, "extract_by_name mismatch"
assert not omnizip_py.Cabinet.search(b"MSCF" + bytes(32)), "false signature parsed"
assert omnizip_py.detect_format(data) == "cab", "detect wrong"
merged = cab.append(cab)
assert len(merged.files()) == len(files) * 2, "append lost files"
print(f"python smoke: cab {len(files)} files listed, extract ok")

zip_data = (fixtures / "hello.zip").read_bytes()
assert omnizip_py.extraction_detect(zip_data) == "zip", "nested detect wrong"
extracted = omnizip_py.extraction_extract(zip_data, "hello.zip")
expected = [("hello.txt", b"hello\n"), ("dir/nested.txt", b"nested\n")]
assert extracted == expected, f"nested extract mismatch: {extracted}"
recursive = omnizip_py.extraction_extract_recursive(zip_data, "hello.zip")
assert recursive == expected, f"nested recursive mismatch: {recursive}"
try:
    omnizip_py.extraction_extract(b"plainly not an archive", "plain.txt")
    raise AssertionError("non-archive extraction did not raise")
except ValueError:
    pass
print("python smoke: nested detect/extract/recursive ok")
