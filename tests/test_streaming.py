"""Streaming file, directory, extraction and chunked-file API tests."""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
import zipfile

import omnizip

PAYLOAD = (b"omnizip streaming payload " * 2048) + bytes(range(256))


class StreamingFileTests(unittest.TestCase):
    def test_gzip_compress_file_matches_bytes_api(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "input.bin"
            src.write_bytes(PAYLOAD)
            gz = td / "input.bin.gz"
            self.assertEqual(omnizip.compress_file(str(src), str(gz), codec="gzip"), str(gz))
            data = gz.read_bytes()
            self.assertEqual(data, omnizip.compress(PAYLOAD, "gzip"))
            self.assertEqual(omnizip.decompress(data, "gzip"), PAYLOAD)
            out = td / "out.bin"
            self.assertEqual(omnizip.decompress_file(str(gz), str(out)), str(out))
            self.assertEqual(out.read_bytes(), PAYLOAD)

    def test_streaming_codecs_roundtrip_and_wire_compat(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "input.bin"
            src.write_bytes(PAYLOAD)
            cases = (
                ("gzip", ".gz", True),
                ("deflate", ".deflate", False),
                ("zstd", ".zst", True),
                ("bzip2", ".bz2", True),
            )
            for codec, suffix, inferable in cases:
                with self.subTest(codec=codec):
                    comp = td / f"input{suffix}"
                    omnizip.compress_file(str(src), str(comp), codec=codec)
                    blob = comp.read_bytes()
                    # The standard bytes API decodes the streaming output.
                    self.assertEqual(omnizip.decompress(blob, codec), PAYLOAD)
                    restored = td / f"restored-{codec}.bin"
                    omnizip.decompress_file(str(comp), str(restored), codec=codec)
                    self.assertEqual(restored.read_bytes(), PAYLOAD)
                    if inferable:
                        inferred = td / f"inferred-{codec}.bin"
                        omnizip.decompress_file(str(comp), str(inferred))
                        self.assertEqual(inferred.read_bytes(), PAYLOAD)

    def test_decompress_file_streams_oneshot_codec_output(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            cases = (
                ("gzip", ".gz", True),
                ("bzip2", ".bz2", True),
                ("zstd", ".zst", True),
                ("deflate", ".deflate", False),
            )
            for codec, suffix, inferable in cases:
                with self.subTest(codec=codec):
                    comp = td / f"one-shot{suffix}"
                    comp.write_bytes(omnizip.compress(PAYLOAD, codec))
                    out = td / f"one-shot-{codec}.out"
                    if inferable:
                        omnizip.decompress_file(str(comp), str(out))
                    else:
                        omnizip.decompress_file(str(comp), str(out), codec=codec)
                    self.assertEqual(out.read_bytes(), PAYLOAD)

    def test_compress_file_containers(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "entry.bin"
            src.write_bytes(PAYLOAD)
            for suffix, fmt in ((".zip", "zip"), (".tar", "tar")):
                with self.subTest(fmt=fmt):
                    out = td / f"single{suffix}"
                    omnizip.compress_file(str(src), str(out))
                    blob = out.read_bytes()
                    self.assertEqual(
                        blob, omnizip.create_bytes({"entry.bin": PAYLOAD}, fmt)
                    )
                    arc = omnizip.Archive.from_bytes(blob)
                    self.assertEqual(arc.names(), ["entry.bin"])
                    self.assertEqual(arc.read("entry.bin"), PAYLOAD)

    def test_stream_compress_is_deterministic(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "det.bin"
            src.write_bytes(PAYLOAD)
            for codec in ("gzip", "deflate", "zstd", "bzip2"):
                with self.subTest(codec=codec):
                    first = td / f"a-{codec}.bin"
                    second = td / f"b-{codec}.bin"
                    omnizip.compress_file(str(src), str(first), codec=codec)
                    omnizip.compress_file(str(src), str(second), codec=codec)
                    self.assertEqual(first.read_bytes(), second.read_bytes())

    def test_in_place_compress_and_decompress(self):
        with tempfile.TemporaryDirectory() as td:
            path = pathlib.Path(td) / "inplace.bin"
            path.write_bytes(PAYLOAD)
            omnizip.compress_file(str(path), str(path), codec="gzip")
            self.assertEqual(path.read_bytes()[:2], b"\x1f\x8b")
            self.assertEqual(omnizip.decompress(path.read_bytes(), "gzip"), PAYLOAD)
            omnizip.decompress_file(str(path), str(path), codec="gzip")
            self.assertEqual(path.read_bytes(), PAYLOAD)


class StreamingDirectoryTests(unittest.TestCase):
    FILES = {
        "a.txt": b"alpha",
        "sub/b.bin": bytes(range(256)) * 4,
        "sub/deep/c.txt": b"gamma",
    }

    def _make_tree(self, td):
        root = td / "tree"
        for rel, data in self.FILES.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        return root

    def test_streaming_directory_formats_roundtrip(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            root = self._make_tree(td)
            expected_names = sorted(self.FILES)
            cases = (
                (".zip", "zip"),
                (".tar", "tar"),
                (".tar.gz", "tar.gz"),
                (".tar.bz2", "tar.bz2"),
            )
            for suffix, fmt in cases:
                with self.subTest(fmt=fmt):
                    arc = td / f"tree{suffix}"
                    omnizip.compress_directory(str(root), str(arc))
                    listed = sorted(
                        e["name"] for e in omnizip.list_archive(str(arc))
                    )
                    self.assertEqual(listed, expected_names)
                    out = td / ("out-" + fmt.replace(".", "_"))
                    names = omnizip.extract_archive(str(arc), str(out))
                    self.assertEqual(sorted(names), expected_names)
                    for rel, data in self.FILES.items():
                        self.assertEqual((out / rel).read_bytes(), data)

    def test_streaming_directory_parity_with_bytes_archive(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            root = self._make_tree(td)
            entries = [(name, self.FILES[name]) for name in sorted(self.FILES)]
            for suffix, fmt in (
                (".zip", "zip"),
                (".tar", "tar"),
                (".tar.gz", "tar.gz"),
            ):
                with self.subTest(fmt=fmt):
                    arc = td / f"parity{suffix}"
                    omnizip.compress_directory(str(root), str(arc))
                    self.assertEqual(
                        arc.read_bytes(), omnizip.create_bytes(entries, fmt)
                    )
            arc = td / "parity.tar.bz2"
            omnizip.compress_directory(str(root), str(arc))
            self.assertEqual(
                omnizip.decompress(arc.read_bytes(), "bzip2"),
                omnizip.create_bytes(entries, "tar"),
            )

    def test_compress_directory_output_inside_tree(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            root = self._make_tree(td)
            arc = root / "out.zip"
            omnizip.compress_directory(str(root), str(arc))
            names = sorted(e["name"] for e in omnizip.list_archive(str(arc)))
            self.assertEqual(names, sorted(self.FILES))
            self.assertFalse(
                [p for p in root.rglob("*") if "omnizip-tmp" in p.name]
            )

    def test_compress_directory_rejects_file_path(self):
        with tempfile.TemporaryDirectory() as td:
            path = pathlib.Path(td) / "not-a-dir.txt"
            path.write_bytes(b"x")
            with self.assertRaises(ValueError):
                omnizip.compress_directory(str(path), str(pathlib.Path(td) / "x.zip"))


class StreamingExtractionTests(unittest.TestCase):
    ENTRIES = {"hello.txt": b"hello\n", "dir/nested.bin": bytes(range(256))}

    def test_extract_archive_streams_and_preserves_names(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            cases = (
                ("zip", ".zip"),
                ("tar", ".tar"),
                ("tar.gz", ".tar.gz"),
                ("tar.bz2", ".tar.bz2"),
                ("tar.xz", ".tar.xz"),
            )
            for fmt, suffix in cases:
                with self.subTest(fmt=fmt):
                    archive = td / f"a{suffix}"
                    omnizip.create_archive(str(archive), self.ENTRIES, format=fmt)
                    out = td / ("out-" + fmt.replace(".", "_"))
                    names = omnizip.extract_archive(str(archive), str(out))
                    expected = [e["name"] for e in omnizip.list_archive(str(archive))]
                    self.assertEqual(names, expected)
                    self.assertEqual((out / "hello.txt").read_bytes(), b"hello\n")
                    self.assertEqual(
                        (out / "dir" / "nested.bin").read_bytes(),
                        bytes(range(256)),
                    )

    def test_extract_archive_single_file_stream(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            data = (b"single stream extraction " * 200) + bytes(range(256))
            src = td / "note.txt"
            src.write_bytes(data)
            for suffix in (".gz", ".bz2", ".zst"):
                with self.subTest(suffix=suffix):
                    comp = td / f"note.txt{suffix}"
                    omnizip.compress_file(str(src), str(comp))
                    out = td / ("out-" + suffix.lstrip("."))
                    names = omnizip.extract_archive(str(comp), str(out))
                    self.assertEqual(names, ["note.txt"])
                    self.assertEqual((out / "note.txt").read_bytes(), data)

    def test_extract_archive_policy_bounds(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            archive = td / "bounded.zip"
            archive.write_bytes(
                omnizip.create_bytes(
                    {"one.bin": b"a" * 200, "two.bin": b"b" * 200}, "zip"
                )
            )
            with self.assertRaises(ValueError):
                omnizip.extract_archive(
                    str(archive), str(td / "out-size"), max_entry_size=100
                )
            with self.assertRaises(ValueError):
                omnizip.extract_archive(
                    str(archive), str(td / "out-total"), max_total_size=250
                )
            with self.assertRaises(ValueError):
                omnizip.extract_archive(
                    str(archive), str(td / "out-count"), max_entry_count=1
                )
            zeros = td / "zeros.zip"
            zeros.write_bytes(
                omnizip.create_bytes({"zeros.bin": b"\0" * (2 * 1024 * 1024)}, "zip")
            )
            with self.assertRaises(ValueError):
                omnizip.extract_archive(str(zeros), str(td / "out-ratio"), max_ratio=2)
            out = td / "out-buffer"
            names = omnizip.extract_archive(str(archive), str(out), buffer_size=128)
            self.assertEqual(sorted(names), ["one.bin", "two.bin"])
            self.assertEqual((out / "one.bin").read_bytes(), b"a" * 200)

    def test_extract_archive_rejects_traversal(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            archive = td / "evil.zip"
            with zipfile.ZipFile(archive, "w") as zf:
                zf.writestr("../escape.txt", b"bad")
            out = td / "out"
            with self.assertRaises(ValueError):
                omnizip.extract_archive(str(archive), str(out))
            self.assertFalse((td / "escape.txt").exists())

    def test_archive_extract_policy_bounds(self):
        blob = omnizip.create_bytes({"one.bin": b"a" * 200}, "zip")
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaises(ValueError):
                omnizip.Archive.from_bytes(blob).extract(td, max_entry_size=100)
            out = pathlib.Path(td) / "ok"
            omnizip.Archive.from_bytes(blob).extract(str(out), max_entry_size=1024)
            self.assertEqual((out / "one.bin").read_bytes(), b"a" * 200)


class ChunkedFileTests(unittest.TestCase):
    DATA = (b"chunked omnizip payload " * 8192) + bytes(range(256))

    def test_chunked_roundtrip_codecs(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "chunked.bin"
            src.write_bytes(self.DATA)
            for codec in ("zstd", "xz", "bzip2", "brotli", "libdeflate"):
                with self.subTest(codec=codec):
                    archived = td / f"chunked-{codec}.ozck"
                    restored = td / f"restored-{codec}.bin"
                    budget = 8 * 1024 * 1024
                    stats = omnizip.compress_file_chunked(
                        str(src),
                        str(archived),
                        codec=codec,
                        chunk_size=16 * 1024,
                        memory_budget=budget,
                    )
                    self.assertGreaterEqual(stats["chunks"], 2)
                    self.assertEqual(stats["plaintext_bytes"], len(self.DATA))
                    self.assertLessEqual(stats["peak_memory_bytes"], budget)
                    self.assertEqual(archived.read_bytes()[:4], b"OZCK")
                    out_stats = omnizip.decompress_file_chunked(
                        str(archived), str(restored)
                    )
                    self.assertEqual(out_stats["plaintext_bytes"], len(self.DATA))
                    self.assertEqual(restored.read_bytes(), self.DATA)

    def test_chunked_explicit_codec(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "explicit.bin"
            src.write_bytes(self.DATA)
            archived = td / "explicit.ozck"
            restored = td / "restored.bin"
            omnizip.compress_file_chunked(
                str(src),
                str(archived),
                codec="bzip2",
                chunk_size=32 * 1024,
                memory_budget=4 * 1024 * 1024,
            )
            omnizip.decompress_file_chunked(
                str(archived), str(restored), codec="bzip2", memory_budget=4 * 1024 * 1024
            )
            self.assertEqual(restored.read_bytes(), self.DATA)

    def test_chunked_budget_error(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            src = td / "small.bin"
            src.write_bytes(b"data" * 1024)
            out = td / "tiny.ozck"
            with self.assertRaises(ValueError):
                omnizip.compress_file_chunked(
                    str(src), str(out), codec="zstd", memory_budget=512
                )
            self.assertFalse(out.exists())
            with self.assertRaises(ValueError):
                omnizip.compress_file_chunked(
                    str(src),
                    str(out),
                    codec="zstd",
                    chunk_size=4 * 1024 * 1024,
                    memory_budget=1024 * 1024,
                    spill_to_disk=False,
                )
            self.assertFalse(out.exists())
            with self.assertRaises(ValueError):
                omnizip.compress_file_chunked(str(src), str(out), codec="nope")

    def test_chunked_disk_spill(self):
        with tempfile.TemporaryDirectory() as td:
            td = pathlib.Path(td)
            data = b"spill " * (1024 * 1024)
            src = td / "spill.bin"
            src.write_bytes(data)
            archived = td / "spill.ozck"
            restored = td / "restored.bin"
            budget = 1024 * 1024
            stats = omnizip.compress_file_chunked(
                str(src),
                str(archived),
                codec="zstd",
                chunk_size=4 * 1024 * 1024,
                memory_budget=budget,
                spill_to_disk=True,
            )
            self.assertGreater(stats["spilled_chunks"], 0)
            self.assertLessEqual(stats["peak_memory_bytes"], budget)
            omnizip.decompress_file_chunked(
                str(archived), str(restored), memory_budget=4 * 1024 * 1024
            )
            self.assertEqual(restored.read_bytes(), data)


class LargeFileMemoryTests(unittest.TestCase):
    @unittest.skipIf(sys.platform.startswith("win"), "resource module is POSIX-only")
    def test_streaming_helpers_keep_rss_bounded(self):
        script = r"""
import json, os, pathlib, resource, sys, tempfile
import omnizip

SIZE = 48 * 1024 * 1024
CHUNK = b"omnizip streaming memory check " * 4096

def make_file(path):
    with open(path, "wb") as handle:
        written = 0
        while written < SIZE:
            piece = CHUNK[: min(len(CHUNK), SIZE - written)]
            handle.write(piece)
            written += len(piece)

with tempfile.TemporaryDirectory() as td:
    td = pathlib.Path(td)
    src = td / "big.bin"
    make_file(src)

    gz = td / "big.bin.gz"
    omnizip.compress_file(str(src), str(gz))
    restored = td / "restored.bin"
    omnizip.decompress_file(str(gz), str(restored))
    assert restored.stat().st_size == SIZE

    tree = td / "tree"
    (tree / "sub").mkdir(parents=True)
    os.link(src, tree / "a.bin")
    os.link(src, tree / "sub" / "b.bin")
    archive = td / "tree.tar.gz"
    omnizip.compress_directory(str(tree), str(archive))
    out = td / "out"
    omnizip.extract_archive(str(archive), str(out))
    assert (out / "a.bin").stat().st_size == SIZE
    assert (out / "sub" / "b.bin").stat().st_size == SIZE

    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    if sys.platform != "darwin":
        peak *= 1024
    print(json.dumps({"peak_bytes": peak, "size": SIZE}))
"""
        result = subprocess.run(
            [sys.executable, "-c", script],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        info = json.loads(result.stdout.strip().splitlines()[-1])
        # Streaming peak stays far below the multi-copy one-shot working set
        # (input + archive + decoded + output is roughly 4x the file size).
        # Headroom accounts for interpreter/allocator overhead, especially the
        # higher baseline RSS of free-threaded CPython.
        self.assertLess(info["peak_bytes"], info["size"] + 128 * 1024 * 1024)


if __name__ == "__main__":
    unittest.main()
