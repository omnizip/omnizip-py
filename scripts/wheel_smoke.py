#!/usr/bin/env python3
"""Smoke test for the INSTALLED `omnizip` wheel package.

Run with the wheel installed into the current interpreter:

    python scripts/wheel_smoke.py [fixtures-dir]

Exercises the distribution's public package surface — `import omnizip`,
top-level format classes and `omnizip.extraction` — against the committed fixtures.
"""

import importlib.metadata
import pathlib
import shutil
import sys
import tempfile

import omnizip
from omnizip import extraction

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "fixtures"


def check_formats() -> None:
    data = (FIXTURES / "simple_none.cab").read_bytes()
    assert omnizip.detect(data) == "cab", "detect did not report cab"

    cab = omnizip.Cabinet.parse(data)
    files = cab.files()
    folders = cab.folders()
    assert files, "no files listed"
    assert folders, "no folders listed"

    name, size, _folder_index = files[0]
    content = cab.extract_file(0)
    assert content, "extract_file empty"
    assert len(content) == size, "extract_file size mismatch"
    assert cab.extract_by_name(name) == content, "extract_by_name mismatch"
    assert not omnizip.Cabinet.search(b"MSCF" + bytes(32)), "false signature parsed"
    merged = cab.append(cab)
    assert len(merged.files()) == len(files) * 2, "append lost files"

    bindings = FIXTURES / "bindings"

    # CHM
    chm_data = (bindings / "imlib2.chm").read_bytes()
    assert omnizip.detect(chm_data) == "chm", "chm detect"
    chm = omnizip.Chm.parse(chm_data)
    chm_files = {name.lstrip("/"): size for name, size, _, _ in chm.files()}
    assert chm_files.get("index.html") == 38719, "chm list"
    assert len(chm.extract("index.html")) == 38719, "chm extract"
    assert chm.extract("missing") is None, "chm missing entry"
    assert len(chm.extract_all()) == len(chm.files()), "chm extract_all"

    # LIT
    lit_data = (FIXTURES / "lit_lzx.lit").read_bytes()
    assert omnizip.detect(lit_data) == "lit", "lit detect"
    lit = omnizip.Lit.parse(lit_data)
    lit_files = lit.files(True)
    assert any(f[0] == "/data/book/text" and f[1] == "text.txt" for f in lit_files), "lit manifest"
    assert lit.extract("/data/readme.txt") == b"plain section-0 readme\n", "lit section 0"
    assert len(lit.extract("/data/book/text")) == 74000, "lit lzx extract"
    sections = lit.sections()
    assert any(s[1] == "MSCompressed" and s[3] for s in sections), "lit sections"
    lit2 = omnizip.Lit.parse((FIXTURES / "lit_ruby_compressor.lit").read_bytes())
    assert lit2.extract("sub/b.txt") == b"second LIT file\n", "lit ruby-generated extract"

    # HLP
    hlp_data = (bindings / "se.hlp").read_bytes()
    assert omnizip.detect(hlp_data) == "hlp", "hlp detect"
    hlp = omnizip.Hlp.parse(hlp_data)
    assert hlp.format_name() == "winhelp4", "hlp format"
    assert len(hlp.files()) == 9, "hlp list"
    assert hlp.extract("|SYSTEM"), "hlp extract"
    assert len(hlp.extract_all()) == 9, "hlp extract_all"

    # KWAJ
    kwaj_data = (bindings / "f00.kwj").read_bytes()
    assert omnizip.detect(kwaj_data) == "kwaj", "kwaj detect"
    assert omnizip.kwaj_parse(kwaj_data)[0] == "None", "kwaj header"
    assert omnizip.kwaj_extract(kwaj_data) == (bindings / "f00.out").read_bytes(), "kwaj extract"

    # SZDD
    szdd_data = (bindings / "sample.szdd").read_bytes()
    assert omnizip.detect(szdd_data) == "szdd", "szdd detect"
    assert omnizip.szdd_parse(szdd_data)[0] == "normal", "szdd header"
    assert omnizip.szdd_parse(szdd_data)[2] == ord("t"), "szdd missing char"
    assert omnizip.szdd_extract(szdd_data) == (bindings / "sample.out").read_bytes(), "szdd extract"

    # OAB
    oab_simple = (bindings / "test_simple.oab").read_bytes()
    assert omnizip.detect(oab_simple) == "oab", "oab detect"
    assert (
        omnizip.oab_decompress_full(oab_simple)
        == b"Hello, World! This is a test file.\n"
    ), "oab full"
    oab_large = (bindings / "test_large.oab").read_bytes()
    assert len(omnizip.oab_decompress_full(oab_large)) > 0, "oab large"

    # InstallShield
    is_dir = FIXTURES / "installshield" / "v5_basic"
    hdr = (is_dir / "data1.hdr").read_bytes()
    assert omnizip.detect(hdr) == "install_shield", "installshield detect"
    isc = omnizip.InstallShield.open(str(is_dir / "data1.hdr"))
    is_files = isc.files()
    assert [f["name"] for f in is_files] == [
        "Program Files\\readme.txt",
        "Program Files\\app.bin",
        "Program Files\\empty.bin",
    ], "installshield list"
    assert isc.directories() == ["Program Files"], "installshield directories"
    assert isc.test_all() == (3, 0, []), "installshield test_all"
    out = tempfile.mkdtemp(prefix="format-smoke-")
    try:
        extracted, failed, failures = isc.extract_all(out)
        assert (extracted, failed, failures) == (3, 0, []), "installshield extract_all"
        assert (pathlib.Path(out) / "Program Files" / "readme.txt").read_bytes() == b"readme"
    finally:
        shutil.rmtree(out)


def check_extraction() -> None:
    data = (FIXTURES / "hello.zip").read_bytes()

    assert extraction.detect(data) == "zip", f"detect wrong: {extraction.detect(data)!r}"

    files = extraction.extract(data, "hello.zip")
    expected = [("hello.txt", b"hello\n"), ("dir/nested.txt", b"nested\n")]
    got = [(path, bytes(content)) for path, content in files]
    assert got == expected, f"extract mismatch: {got!r}"

    recursive = extraction.extract_recursive(data, "hello.zip")
    got = [(path, bytes(content)) for path, content in recursive]
    assert got == expected, f"extract_recursive mismatch: {got!r}"

    try:
        extraction.extract(b"plainly not an archive", "plain.txt")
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


def check_streaming() -> None:
    with tempfile.TemporaryDirectory() as td:
        td = pathlib.Path(td)
        src = td / "stream.bin"
        src.write_bytes(b"streaming smoke " * 1024)
        gz = td / "stream.bin.gz"
        omnizip.compress_file(str(src), str(gz))
        restored = td / "restored.bin"
        omnizip.decompress_file(str(gz), str(restored))
        assert restored.read_bytes() == src.read_bytes(), "gzip stream round-trip"
        assert gz.read_bytes() == omnizip.compress(src.read_bytes(), "gzip"), (
            "streaming gzip differs from bytes API"
        )

        tree = td / "tree"
        (tree / "sub").mkdir(parents=True)
        (tree / "a.txt").write_bytes(b"alpha")
        (tree / "sub" / "b.txt").write_bytes(b"beta")
        for suffix in ("tar", "tar.gz", "tar.bz2", "zip"):
            arc = td / f"tree.{suffix}"
            omnizip.compress_directory(str(tree), str(arc))
            out = td / f"out-{suffix}"
            names = omnizip.extract_archive(str(arc), str(out))
            assert sorted(names) == ["a.txt", "sub/b.txt"], f"extract names {suffix}"
            assert (out / "sub" / "b.txt").read_bytes() == b"beta"
        try:
            omnizip.extract_archive(
                str(td / "tree.zip"), str(td / "overflow"), max_entry_size=1
            )
            raise AssertionError("policy bound did not raise")
        except ValueError:
            pass

        ozck = td / "stream.ozck"
        stats = omnizip.compress_file_chunked(
            str(src),
            str(ozck),
            codec="zstd",
            chunk_size=4096,
            memory_budget=1024 * 1024,
        )
        assert stats["peak_memory_bytes"] <= 1024 * 1024, "chunked peak over budget"
        out = td / "unozck.bin"
        omnizip.decompress_file_chunked(str(ozck), str(out))
        assert out.read_bytes() == src.read_bytes(), "chunked round-trip"


def main() -> None:
    assert hasattr(omnizip, "Cabinet") and hasattr(omnizip, "extraction")
    check_core()
    check_formats()
    check_extraction()
    check_streaming()
    version = importlib.metadata.version("omnizip")
    print(
        f"wheel smoke ok: omnizip {version} — codecs, archives, "
        "archive formats + extraction"
    )


if __name__ == "__main__":
    main()
