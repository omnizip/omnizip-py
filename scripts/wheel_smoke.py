#!/usr/bin/env python3
"""Smoke test for the INSTALLED `omnizip` wheel package.

Run with the wheel installed into the current interpreter:

    python scripts/wheel_smoke.py [fixtures-dir]

Exercises the distribution's public package surface — `import omnizip`,
`omnizip.microsoft`, `omnizip.nested` — against the committed fixtures.
"""

import importlib.metadata
import pathlib
import shutil
import sys
import tempfile

import omnizip
from omnizip import microsoft, nested

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "fixtures"


def check_microsoft() -> None:
    data = (FIXTURES / "simple_none.cab").read_bytes()
    assert microsoft.detect(data) == "cab", "detect did not report cab"

    cab = microsoft.Cabinet.parse(data)
    files = cab.files()
    folders = cab.folders()
    assert files, "no files listed"
    assert folders, "no folders listed"

    name, size, _folder_index = files[0]
    content = cab.extract_file(0)
    assert content, "extract_file empty"
    assert len(content) == size, "extract_file size mismatch"
    assert cab.extract_by_name(name) == content, "extract_by_name mismatch"
    assert not microsoft.Cabinet.search(b"MSCF" + bytes(32)), "false signature parsed"
    merged = cab.append(cab)
    assert len(merged.files()) == len(files) * 2, "append lost files"

    bindings = FIXTURES / "bindings"

    # CHM
    chm_data = (bindings / "imlib2.chm").read_bytes()
    assert microsoft.detect(chm_data) == "chm", "chm detect"
    chm = microsoft.Chm.parse(chm_data)
    chm_files = {name.lstrip("/"): size for name, size, _, _ in chm.files()}
    assert chm_files.get("index.html") == 38719, "chm list"
    assert len(chm.extract("index.html")) == 38719, "chm extract"
    assert chm.extract("missing") is None, "chm missing entry"
    assert len(chm.extract_all()) == len(chm.files()), "chm extract_all"

    # LIT
    lit_data = (FIXTURES / "lit_lzx.lit").read_bytes()
    assert microsoft.detect(lit_data) == "lit", "lit detect"
    lit = microsoft.Lit.parse(lit_data)
    lit_files = lit.files(True)
    assert any(f[0] == "/data/book/text" and f[1] == "text.txt" for f in lit_files), "lit manifest"
    assert lit.extract("/data/readme.txt") == b"plain section-0 readme\n", "lit section 0"
    assert len(lit.extract("/data/book/text")) == 74000, "lit lzx extract"
    sections = lit.sections()
    assert any(s[1] == "MSCompressed" and s[3] for s in sections), "lit sections"
    lit2 = microsoft.Lit.parse((FIXTURES / "lit_ruby_compressor.lit").read_bytes())
    assert lit2.extract("sub/b.txt") == b"second LIT file\n", "lit ruby-generated extract"

    # HLP
    hlp_data = (bindings / "se.hlp").read_bytes()
    assert microsoft.detect(hlp_data) == "hlp", "hlp detect"
    hlp = microsoft.Hlp.parse(hlp_data)
    assert hlp.format_name() == "winhelp4", "hlp format"
    assert len(hlp.files()) == 9, "hlp list"
    assert hlp.extract("|SYSTEM"), "hlp extract"
    assert len(hlp.extract_all()) == 9, "hlp extract_all"

    # KWAJ
    kwaj_data = (bindings / "f00.kwj").read_bytes()
    assert microsoft.detect(kwaj_data) == "kwaj", "kwaj detect"
    assert microsoft.kwaj_parse(kwaj_data)[0] == "None", "kwaj header"
    assert microsoft.kwaj_extract(kwaj_data) == (bindings / "f00.out").read_bytes(), "kwaj extract"

    # SZDD
    szdd_data = (bindings / "sample.szdd").read_bytes()
    assert microsoft.detect(szdd_data) == "szdd", "szdd detect"
    assert microsoft.szdd_parse(szdd_data)[0] == "normal", "szdd header"
    assert microsoft.szdd_parse(szdd_data)[2] == ord("t"), "szdd missing char"
    assert microsoft.szdd_extract(szdd_data) == (bindings / "sample.out").read_bytes(), "szdd extract"

    # OAB
    oab_simple = (bindings / "test_simple.oab").read_bytes()
    assert microsoft.detect(oab_simple) == "oab", "oab detect"
    assert (
        microsoft.oab_decompress_full(oab_simple)
        == b"Hello, World! This is a test file.\n"
    ), "oab full"
    oab_large = (bindings / "test_large.oab").read_bytes()
    assert len(microsoft.oab_decompress_full(oab_large)) > 0, "oab large"

    # InstallShield
    is_dir = FIXTURES / "installshield" / "v5_basic"
    hdr = (is_dir / "data1.hdr").read_bytes()
    assert microsoft.detect(hdr) == "install_shield", "installshield detect"
    isc = microsoft.InstallShield.open(str(is_dir / "data1.hdr"))
    is_files = isc.files()
    assert [f["name"] for f in is_files] == [
        "Program Files\\readme.txt",
        "Program Files\\app.bin",
        "Program Files\\empty.bin",
    ], "installshield list"
    assert isc.directories() == ["Program Files"], "installshield directories"
    assert isc.test_all() == (3, 0, []), "installshield test_all"
    out = tempfile.mkdtemp(prefix="microsoft-smoke-")
    try:
        extracted, failed, failures = isc.extract_all(out)
        assert (extracted, failed, failures) == (3, 0, []), "installshield extract_all"
        assert (pathlib.Path(out) / "Program Files" / "readme.txt").read_bytes() == b"readme"
    finally:
        shutil.rmtree(out)


def check_nested() -> None:
    data = (FIXTURES / "hello.zip").read_bytes()

    assert nested.detect(data) == "zip", f"detect wrong: {nested.detect(data)!r}"

    files = nested.extract(data, "hello.zip")
    expected = [("hello.txt", b"hello\n"), ("dir/nested.txt", b"nested\n")]
    got = [(path, bytes(content)) for path, content in files]
    assert got == expected, f"extract mismatch: {got!r}"

    recursive = nested.extract_recursive(data, "hello.zip")
    got = [(path, bytes(content)) for path, content in recursive]
    assert got == expected, f"extract_recursive mismatch: {got!r}"

    try:
        nested.extract(b"plainly not an archive", "plain.txt")
        raise AssertionError("non-archive extraction did not raise")
    except ValueError:
        pass


def check_core() -> None:
    payload = (b"omnizip core smoke\n" * 100) + bytes(range(256))
    for codec in ("zstd", "xz", "bzip2", "gzip", "brotli", "lz4", "snappy", "deflate"):
        blob = omnizip.compress(payload, codec)
        assert omnizip.decompress(blob, codec) == payload, f"{codec} round-trip"
        if codec in ("zstd", "xz", "bzip2", "gzip"):
            assert omnizip.detect(blob) == codec, f"{codec} detect: {omnizip.detect(blob)}"

    entries = {"hello.txt": b"hello\n", "dir/data.bin": bytes(range(256))}
    for fmt in ("zip", "tar", "7z", "tar.gz"):
        archive_blob = omnizip.create_bytes(entries, fmt)
        archive = omnizip.Archive.from_bytes(archive_blob)
        assert sorted(archive.names()) == ["dir/data.bin", "hello.txt"], fmt
        assert archive.read("hello.txt") == b"hello\n", fmt
        assert archive.read("dir/data.bin") == bytes(range(256)), fmt

    with tempfile.TemporaryDirectory() as td:
        path = pathlib.Path(td) / "smoke.tar.gz"
        omnizip.create_archive(str(path), entries)
        assert len(omnizip.list_archive(str(path))) == 2
        out = pathlib.Path(td) / "out"
        omnizip.extract_archive(str(path), str(out))
        assert (out / "hello.txt").read_bytes() == b"hello\n"


def main() -> None:
    assert hasattr(omnizip, "microsoft") and hasattr(omnizip, "nested")
    check_core()
    check_microsoft()
    check_nested()
    version = importlib.metadata.version("omnizip")
    print(
        f"wheel smoke ok: omnizip {version} — codecs, archives, "
        "microsoft formats + nested extraction"
    )


if __name__ == "__main__":
    main()
