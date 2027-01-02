"""Public API tests for the installed `omnizip` package."""

import importlib.metadata
import pathlib
import tempfile
import unittest

import omnizip
from omnizip import extraction

FIXTURES = pathlib.Path(__file__).resolve().parent.parent / "fixtures"


class VersionTests(unittest.TestCase):
    def test_version_and_engine_version(self):
        self.assertRegex(omnizip.__version__, r"^\d+\.\d+\.\d+$")
        self.assertRegex(omnizip.__engine_version__, r"^\d+\.\d+\.\d+$")
        self.assertEqual(omnizip.__version__, importlib.metadata.version("omnizip"))
        self.assertEqual(omnizip.__engine_version__, "1.0.0")


class FormatTests(unittest.TestCase):
    def test_submodule_exports(self):
        self.assertTrue(hasattr(omnizip, "Cabinet"))
        self.assertEqual(omnizip.detect((FIXTURES / "simple_none.cab").read_bytes()), "cab")
        self.assertIsNone(omnizip.detect(b"not an archive"))

    def test_cab_extract(self):
        data = (FIXTURES / "simple_none.cab").read_bytes()
        cab = omnizip.Cabinet.parse(data)
        files = cab.files()
        self.assertTrue(files)
        name, size, _ = files[0]
        content = cab.extract_file(0)
        self.assertEqual(len(content), size)
        self.assertEqual(cab.extract_by_name(name), content)
        self.assertEqual(len(cab.append(cab).files()), len(files) * 2)

    def test_chm(self):
        chm = omnizip.Chm.parse((FIXTURES / "bindings" / "imlib2.chm").read_bytes())
        self.assertTrue(chm.files())
        self.assertIsNotNone(chm.extract("index.html"))

    def test_lit(self):
        lit = omnizip.Lit.parse((FIXTURES / "lit_lzx.lit").read_bytes())
        self.assertEqual(lit.extract("/data/readme.txt"), b"plain section-0 readme\n")

    def test_hlp(self):
        hlp = omnizip.Hlp.parse((FIXTURES / "bindings" / "se.hlp").read_bytes())
        self.assertEqual(hlp.format_name(), "winhelp4")
        self.assertTrue(hlp.extract("|SYSTEM"))

    def test_small_formats(self):
        bindings = FIXTURES / "bindings"
        kwaj = (bindings / "f00.kwj").read_bytes()
        self.assertEqual(omnizip.kwaj_extract(kwaj), (bindings / "f00.out").read_bytes())
        szdd = (bindings / "sample.szdd").read_bytes()
        self.assertEqual(omnizip.szdd_extract(szdd), (bindings / "sample.out").read_bytes())
        oab = (bindings / "test_simple.oab").read_bytes()
        self.assertEqual(
            omnizip.oab_decompress_full(oab),
            b"Hello, World! This is a test file.\n",
        )

    def test_installshield(self):
        is_dir = FIXTURES / "installshield" / "v5_basic"
        isc = omnizip.InstallShield.open(str(is_dir / "data1.hdr"))
        self.assertEqual(isc.directories(), ["Program Files"])
        self.assertEqual(isc.test_all(), (3, 0, []))
        with tempfile.TemporaryDirectory() as out:
            self.assertEqual(isc.extract_all(out), (3, 0, []))
            self.assertEqual(
                (pathlib.Path(out) / "Program Files" / "readme.txt").read_bytes(),
                b"readme",
            )


class ExtractionTests(unittest.TestCase):
    def test_exports(self):
        self.assertTrue(hasattr(omnizip, "extraction"))
        data = (FIXTURES / "hello.zip").read_bytes()
        self.assertEqual(extraction.detect(data), "zip")
        expected = [("hello.txt", b"hello\n"), ("dir/nested.txt", b"nested\n")]
        self.assertEqual(extraction.extract(data, "hello.zip"), expected)
        self.assertEqual(extraction.extract_recursive(data, "hello.zip"), expected)

    def test_non_archive_raises(self):
        with self.assertRaises(ValueError):
            extraction.extract(b"plainly not an archive", "plain.txt")


class CodecTests(unittest.TestCase):
    DATA = (b"hello omnizip " * 200) + bytes(range(256))

    def test_list_codecs(self):
        codecs = omnizip.list_codecs()
        for name in ("zstd", "xz", "brotli", "bzip2", "gzip", "lz4", "snappy", "zpaq"):
            self.assertIn(name, codecs)
        self.assertIn("zip", omnizip.list_formats())

    def test_roundtrip_common_codecs(self):
        for codec in (
            "zstd",
            "xz",
            "lzma",
            "lzma-alone",
            "lzip",
            "brotli",
            "bzip2",
            "gzip",
            "zlib",
            "libdeflate",
            "deflate",
            "deflate64",
            "lz4",
            "lz4hc",
            "snappy",
            "ppmd7",
            "ppmd8",
            "zpaq",
            "glza",
            "fsst",
            "blosc",
        ):
            with self.subTest(codec=codec):
                compressed = omnizip.compress(self.DATA, codec)
                self.assertNotEqual(compressed, self.DATA)
                self.assertEqual(omnizip.decompress(compressed, codec), self.DATA)

    def test_roundtrip_domain_codecs(self):
        flac_input = self.DATA[: (len(self.DATA) // 4) * 4]
        self.assertEqual(
            omnizip.decompress(omnizip.compress(flac_input, "flac"), "flac"),
            flac_input,
        )
        rice_input = self.DATA[: (len(self.DATA) // 2) * 2]
        self.assertEqual(
            omnizip.decompress(omnizip.compress(rice_input, "ricepp"), "ricepp"),
            rice_input,
        )

    def test_expected_size_check(self):
        blob = omnizip.compress(b"abc", "zstd")
        self.assertEqual(omnizip.decompress(blob, "zstd", expected_size=3), b"abc")
        with self.assertRaises(ValueError):
            omnizip.decompress(blob, "zstd", expected_size=4)

    def test_detect(self):
        self.assertEqual(omnizip.detect(omnizip.compress(b"hello", "zstd")), "zstd")
        self.assertEqual(omnizip.detect(omnizip.compress(b"hello", "gzip")), "gzip")
        self.assertEqual(omnizip.detect(omnizip.create_bytes({"a.txt": b"a"})), "zip")
        self.assertIsNone(omnizip.detect(b"plain text"))


class ArchiveCoreTests(unittest.TestCase):
    ENTRIES = {"hello.txt": b"hello\n", "dir/nested.bin": bytes(range(256))}

    def test_zip_from_bytes(self):
        blob = omnizip.create_bytes(self.ENTRIES, "zip")
        archive = omnizip.Archive.from_bytes(blob)
        self.assertEqual(sorted(archive.names()), ["dir/nested.bin", "hello.txt"])
        self.assertEqual(archive.read("hello.txt"), b"hello\n")
        self.assertEqual(archive.read(0), b"hello\n")
        entries = {e["name"]: e for e in archive.entries()}
        self.assertEqual(entries["hello.txt"]["size"], 6)
        self.assertEqual(entries["hello.txt"]["kind"], "file")

    def test_create_and_read_formats(self):
        for fmt in ("zip", "tar", "7z", "cpio", "xar", "iso", "ole"):
            with self.subTest(fmt=fmt):
                blob = omnizip.create_bytes(self.ENTRIES, fmt)
                archive = omnizip.Archive.from_bytes(blob)
                self.assertIn("hello.txt", archive.names())
                self.assertEqual(archive.read("hello.txt"), b"hello\n")

    def test_compressed_tar_formats(self):
        for fmt in ("tar.gz", "tar.bz2", "tar.xz"):
            with self.subTest(fmt=fmt):
                blob = omnizip.create_bytes(self.ENTRIES, fmt)
                archive = omnizip.Archive.from_bytes(blob)
                self.assertIn("hello.txt", archive.names())
                self.assertEqual(archive.read("hello.txt"), b"hello\n")

    def test_extract_archive_file(self):
        with tempfile.TemporaryDirectory() as td:
            path = pathlib.Path(td) / "test.zip"
            omnizip.create_archive(str(path), self.ENTRIES)
            listed = omnizip.list_archive(str(path))
            self.assertEqual(sorted(e["name"] for e in listed), ["dir/nested.bin", "hello.txt"])
            self.assertEqual(omnizip.read_from_archive(str(path), "hello.txt"), b"hello\n")
            out = pathlib.Path(td) / "out"
            names = omnizip.extract_archive(str(path), str(out))
            self.assertIn("hello.txt", names)
            self.assertEqual((out / "hello.txt").read_bytes(), b"hello\n")
            self.assertEqual((out / "dir" / "nested.bin").read_bytes(), bytes(range(256)))

    def test_archive_from_sequence(self):
        blob = omnizip.create_bytes([("a.txt", b"a"), ("b.txt", b"b")], "tar")
        archive = omnizip.Archive.from_bytes(blob)
        self.assertEqual(sorted(archive.names()), ["a.txt", "b.txt"])


class FileHelperTests(unittest.TestCase):
    def test_compress_and_decompress_file(self):
        with tempfile.TemporaryDirectory() as td:
            src = pathlib.Path(td) / "input.txt"
            src.write_bytes(b"file content " * 100)
            comp = pathlib.Path(td) / "input.txt.zst"
            omnizip.compress_file(str(src), str(comp))
            out = pathlib.Path(td) / "restored.txt"
            omnizip.decompress_file(str(comp), str(out))
            self.assertEqual(out.read_bytes(), src.read_bytes())

    def test_compress_directory(self):
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td) / "tree"
            (root / "sub").mkdir(parents=True)
            (root / "a.txt").write_bytes(b"aaa")
            (root / "sub" / "b.bin").write_bytes(b"bbb")
            archive_path = pathlib.Path(td) / "tree.tar.gz"
            omnizip.compress_directory(str(root), str(archive_path))
            listed = sorted(e["name"] for e in omnizip.list_archive(str(archive_path)))
            self.assertEqual(listed, ["a.txt", "sub/b.bin"])
            out = pathlib.Path(td) / "out"
            omnizip.extract_archive(str(archive_path), str(out))
            self.assertEqual((out / "sub" / "b.bin").read_bytes(), b"bbb")


if __name__ == "__main__":
    unittest.main()


class DeterminismTests(unittest.TestCase):
    """Same input and level must produce the same bytes every time."""

    PAYLOAD = (b"omnizip deterministic payload " * 128) + bytes(range(256))

    def test_codec_double_encode_is_byte_identical(self):
        for codec in ("zstd", "xz", "gzip", "zlib", "bzip2", "lz4", "snappy", "deflate"):
            first = omnizip.compress(self.PAYLOAD, codec, level=6)
            second = omnizip.compress(self.PAYLOAD, codec, level=6)
            self.assertEqual(first, second, f"{codec} output changed between encodes")
            self.assertEqual(omnizip.decompress(first, codec), self.PAYLOAD, codec)

    def test_archive_creation_is_byte_identical(self):
        entries = {"a.txt": b"alpha", "dir/b.bin": bytes(range(256))}
        for fmt in ("zip", "tar"):
            first = omnizip.create_bytes(entries, fmt)
            second = omnizip.create_bytes(entries, fmt)
            self.assertEqual(first, second, f"{fmt} archive bytes changed between creates")
            arc = omnizip.Archive.from_bytes(first)
            self.assertEqual(arc.read("a.txt"), b"alpha")

    def test_extraction_is_stable(self):
        blob = omnizip.create_bytes({"a.txt": b"alpha"}, "zip")
        first = extraction.extract_recursive(blob, "a.zip")
        second = extraction.extract_recursive(blob, "a.zip")
        self.assertEqual(first, second)
