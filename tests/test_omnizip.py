"""Public API tests for the installed `omnizip` package."""

import pathlib
import tempfile
import unittest

import omnizip
from omnizip import cabriolet, excavate

FIXTURES = pathlib.Path(__file__).resolve().parent.parent / "fixtures"


class CabrioletTests(unittest.TestCase):
    def test_submodule_exports(self):
        self.assertTrue(hasattr(omnizip, "cabriolet"))
        self.assertEqual(cabriolet.detect((FIXTURES / "simple_none.cab").read_bytes()), "cab")
        self.assertIsNone(cabriolet.detect(b"not an archive"))

    def test_cab_extract(self):
        data = (FIXTURES / "simple_none.cab").read_bytes()
        cab = cabriolet.Cabinet.parse(data)
        files = cab.files()
        self.assertTrue(files)
        name, size, _ = files[0]
        content = cab.extract_file(0)
        self.assertEqual(len(content), size)
        self.assertEqual(cab.extract_by_name(name), content)
        self.assertEqual(len(cab.append(cab).files()), len(files) * 2)

    def test_chm(self):
        chm = cabriolet.Chm.parse((FIXTURES / "bindings" / "imlib2.chm").read_bytes())
        self.assertTrue(chm.files())
        self.assertIsNotNone(chm.extract("index.html"))

    def test_lit(self):
        lit = cabriolet.Lit.parse((FIXTURES / "lit_lzx.lit").read_bytes())
        self.assertEqual(lit.extract("/data/readme.txt"), b"plain section-0 readme\n")

    def test_hlp(self):
        hlp = cabriolet.Hlp.parse((FIXTURES / "bindings" / "se.hlp").read_bytes())
        self.assertEqual(hlp.format_name(), "winhelp4")
        self.assertTrue(hlp.extract("|SYSTEM"))

    def test_small_formats(self):
        bindings = FIXTURES / "bindings"
        kwaj = (bindings / "f00.kwj").read_bytes()
        self.assertEqual(cabriolet.kwaj_extract(kwaj), (bindings / "f00.out").read_bytes())
        szdd = (bindings / "sample.szdd").read_bytes()
        self.assertEqual(cabriolet.szdd_extract(szdd), (bindings / "sample.out").read_bytes())
        oab = (bindings / "test_simple.oab").read_bytes()
        self.assertEqual(
            cabriolet.oab_decompress_full(oab),
            b"Hello, World! This is a test file.\n",
        )

    def test_installshield(self):
        is_dir = FIXTURES / "installshield" / "v5_basic"
        isc = cabriolet.InstallShield.open(str(is_dir / "data1.hdr"))
        self.assertEqual(isc.directories(), ["Program Files"])
        self.assertEqual(isc.test_all(), (3, 0, []))
        with tempfile.TemporaryDirectory() as out:
            self.assertEqual(isc.extract_all(out), (3, 0, []))
            self.assertEqual(
                (pathlib.Path(out) / "Program Files" / "readme.txt").read_bytes(),
                b"readme",
            )


class ExcavateTests(unittest.TestCase):
    def test_exports(self):
        self.assertTrue(hasattr(omnizip, "excavate"))
        data = (FIXTURES / "hello.zip").read_bytes()
        self.assertEqual(excavate.detect(data), "zip")
        expected = [("hello.txt", b"hello\n"), ("dir/nested.txt", b"nested\n")]
        self.assertEqual(excavate.extract(data, "hello.zip"), expected)
        self.assertEqual(excavate.extract_recursive(data, "hello.zip"), expected)

    def test_non_archive_raises(self):
        with self.assertRaises(ValueError):
            excavate.extract(b"plainly not an archive", "plain.txt")


if __name__ == "__main__":
    unittest.main()
