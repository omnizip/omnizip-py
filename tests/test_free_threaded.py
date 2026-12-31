"""Thread-safety correctness and free-threaded interpreter capability tests.

On a standard GIL-enabled interpreter the concurrent tests exercise the
binding for correctness without claiming parallel speedup. On a
free-threaded interpreter (`PYTHON_GIL=0` / `-X gil=0`) the
FreeThreadedTests additionally assert that importing omnizip does not
re-enable the GIL and that concurrent work keeps it disabled.

Run the free-threaded leg with:

    PYTHON_GIL=0 python3.14t -X gil=0 -m unittest tests.test_free_threaded -v
"""

from concurrent.futures import ThreadPoolExecutor
import sys
import sysconfig
import unittest

import omnizip

FREE_THREADED = bool(sysconfig.get_config_var("Py_GIL_DISABLED"))
GIL_STATE = getattr(sys, "_is_gil_enabled", None)
CODECS = ("zstd", "lz4", "gzip", "deflate")
PAYLOAD = (b"free-threaded omnizip payload " * 256) + bytes(range(256))
WORKERS = 4
TASKS = 12


def compress_roundtrip(index: int) -> int:
    data = PAYLOAD + str(index).encode()
    for codec in CODECS:
        blob = omnizip.compress(data, codec, level=3)
        if omnizip.decompress(blob, codec) != data:
            raise AssertionError(f"{codec} round-trip failed for task {index}")
    return index


class ConcurrentCorrectnessTests(unittest.TestCase):
    """Concurrent calls stay correct and deterministic on every build."""

    def test_concurrent_compression_matches_serial_output(self):
        serial = {
            codec: omnizip.compress(PAYLOAD, codec, level=3) for codec in CODECS
        }
        with ThreadPoolExecutor(max_workers=WORKERS) as pool:
            results = list(pool.map(compress_roundtrip, range(TASKS)))

        self.assertEqual(sorted(results), list(range(TASKS)))
        for codec, expected in serial.items():
            self.assertEqual(
                omnizip.compress(PAYLOAD, codec, level=3),
                expected,
                f"{codec} output changed under concurrent work",
            )

    def test_concurrent_archive_roundtrips(self):
        def build(index: int) -> bytes:
            entries = {
                "a.txt": PAYLOAD,
                "n.bin": bytes([index % 256]) * 64,
            }
            blob = omnizip.create_bytes(entries, "zip")
            arc = omnizip.Archive.from_bytes(blob)
            if arc.read("a.txt") != PAYLOAD:
                raise AssertionError(f"archive read failed for task {index}")
            return blob

        with ThreadPoolExecutor(max_workers=WORKERS) as pool:
            blobs = list(pool.map(build, range(6)))

        self.assertEqual(len(blobs), 6)
        self.assertTrue(all(blobs))


@unittest.skipUnless(
    FREE_THREADED,
    "requires a free-threaded CPython build (Py_GIL_DISABLED=1)",
)
class FreeThreadedTests(unittest.TestCase):
    """Capability checks that only make sense on a free-threaded build."""

    def test_interpreter_is_free_threaded(self):
        self.assertEqual(sysconfig.get_config_var("Py_GIL_DISABLED"), 1)

    def test_import_keeps_gil_disabled(self):
        if GIL_STATE is None:
            self.skipTest("sys._is_gil_enabled is unavailable")
        self.assertFalse(
            GIL_STATE(),
            "GIL is enabled; run with PYTHON_GIL=0 or -X gil=0",
        )

    def test_concurrent_work_keeps_gil_disabled(self):
        if GIL_STATE is None:
            self.skipTest("sys._is_gil_enabled is unavailable")
        with ThreadPoolExecutor(max_workers=WORKERS) as pool:
            list(pool.map(compress_roundtrip, range(TASKS)))
        self.assertFalse(
            GIL_STATE(),
            "omnizip re-enabled the GIL under free-threading",
        )


if __name__ == "__main__":
    unittest.main()
