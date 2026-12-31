# omnizip (Python)

Python bindings for [omnizip](https://github.com/omnizip/omnizip-rs) — a
comprehensive compression and archive library backed by the pure-Rust
engine. One package, the whole library:

- **Core codecs** — `compress(data, codec, level)` / `decompress(data, codec)`:
  zstd, xz/lzma, lzma-alone, lzip, brotli, bzip2, gzip, zlib/deflate,
  deflate64, lz4/lz4hc, snappy, ppmd7/ppmd8, zpaq, glza, fsst, ricepp,
  blosc, flac.
- **Archive containers** — `Archive`, `list_archive`, `extract_archive`,
  `read_from_archive`, `create_archive`, `create_bytes`: zip, tar, 7z,
  rar4/rar5 (read), cpio, xar, iso, rpm, ole, par2, and compressed tar
  streams (`.tar.gz` / `.tar.bz2` / `.tar.xz`).
- **File helpers** — `compress_file`, `decompress_file`,
  `compress_directory`.
- **Archive format classes and helpers** — top-level `Cabinet`, `Chm`, `Hlp`,
  `Lit` and `InstallShield` classes, plus `kwaj_*`, `szdd_*` and `oab_*`
  helpers for CAB (none / MSZIP / LZX / Quantum / LZSS), CHM, HLP (QuickHelp
  + WinHelp), LIT, KWAJ, SZDD, OAB and InstallShield cabinet sets.
- **`omnizip.extraction`** — the separate single-level and recursive
  recursive archive extraction feature over zip, tar, gzip, xz, cpio, rpm, xar,
  OLE, CAB and 7z.

Precompiled abi3 wheels (`cp310-abi3`) are published for Linux (glibc and
musl, x86_64/aarch64 plus best-effort armv7/ppc64le/s390x/riscv64), macOS
(arm64/x86_64), and Windows (amd64/arm64). No compiler needed at install.

### Supported Python builds

| Python build | Wheel | Status |
|---|---|---|
| CPython 3.10+ GIL-enabled | `cp310-abi3` | Supported on every listed platform |
| CPython 3.13t / 3.14t free-threaded | none published | Not supported yet; use a GIL-enabled interpreter |
| CPython 3.15+ free-threaded (PEP 803 `abi3t`) | none published | Planned after `cp314-cp314t` wheels |

The `cp310-abi3` wheel is not installable on free-threaded
(`cp313t`/`cp314t`) builds. Free-threaded wheel builds, smoke checks and
the `abi3t` migration plan are tracked in #30 and documented in
[`docs/free-threaded-python.md`](docs/free-threaded-python.md); no
free-threaded wheel is built or published by this repository yet.

## Install

```sh
pip install omnizip
```

## Quick start

```python
import omnizip

# Codecs
blob = omnizip.compress(b"hello " * 1000, "zstd", level=3)
assert omnizip.decompress(blob, "zstd") == b"hello " * 1000
xz = omnizip.compress(b"hello " * 1000, "xz", level=6)

# Archives (bytes)
archive = omnizip.create_bytes(
    {"hello.txt": b"hello\n", "dir/data.bin": bytes(range(256))},
    format="zip",
)
arc = omnizip.Archive.from_bytes(archive)
print(arc.names())                 # ['hello.txt', 'dir/data.bin']
print(arc.read("hello.txt"))       # b'hello\n'
arc.extract("/tmp/out")

# Archives (files)
omnizip.create_archive("out.tar.gz", {"hello.txt": b"hello\n"})
print(omnizip.list_archive("out.tar.gz"))
omnizip.extract_archive("out.tar.gz", "/tmp/out")

# File helpers
omnizip.compress_file("input.txt", "input.txt.zst")
omnizip.decompress_file("input.txt.zst", "restored.txt")
omnizip.compress_directory("mydir/", "mydir.tar.gz")

# Detection / introspection
assert omnizip.detect(archive) == "zip"
print(omnizip.list_codecs())
print(omnizip.list_formats())
```

Archive format classes and helpers are exported at the top level. Recursive
archive extraction is a separate feature provided by `omnizip.extraction`:

```python
import omnizip
from omnizip import extraction

data = open("simple_none.cab", "rb").read()
assert omnizip.detect(data) == "cab"
cab = omnizip.Cabinet.parse(data)
for name, size, folder in cab.files():
    print(name, size, folder)

files = extraction.extract(open("hello.zip", "rb").read(), "hello.zip")
nested_result = extraction.extract_recursive(open("nested.zip", "rb").read(), "nested.zip")
```

## API overview

### Codecs

- `omnizip.compress(data: bytes, codec: str = "zstd", level: int | None = None) -> bytes`
- `omnizip.decompress(data: bytes, codec: str = "zstd", expected_size: int | None = None) -> bytes`
- `omnizip.list_codecs() -> list[str]`
- `omnizip.detect(data: bytes) -> str | None`

Codec names: `zstd`, `xz`, `lzma`, `lzma-alone`, `lzip`, `brotli`, `bzip2`,
`gzip`, `zlib`, `libdeflate`, `deflate`, `deflate64`, `lz4`, `lz4hc`,
`snappy`, `ppmd7`, `ppmd8`, `zpaq`, `glza`, `fsst`, `ricepp`, `blosc`,
`flac`.

### Archives

- `omnizip.Archive.open(path, password=None)` / `Archive.from_bytes(data, password=None)`
  - `.entries() -> list[dict]` (`name`, `size`, `compressed_size`, `crc32`,
    `mtime`, `mode`, `method`, `kind`, `link_target`)
  - `.names() -> list[str]`
  - `.read(entry: int | str) -> bytes`
  - `.extract(output_dir) -> list[str]`
- `omnizip.extract_archive(path, output_dir, password=None) -> list[str]`
- `omnizip.list_archive(path, password=None) -> list[dict]`
- `omnizip.read_from_archive(path, entry, password=None) -> bytes`
- `omnizip.create_bytes(entries, format="zip") -> bytes` — `entries` is a
  `dict[str, bytes]` or a sequence of `(name, bytes)` pairs
- `omnizip.create_archive(path, entries, format=None) -> str`
- `omnizip.compress_file(input_path, output_path, codec=None, level=None) -> str`
- `omnizip.decompress_file(input_path, output_path, codec=None) -> str`
- `omnizip.compress_directory(input_dir, output_path, format=None) -> str`
- `omnizip.list_formats() -> list[str]`

### Archive format classes and helpers

- `detect(data)` — `"cab"`, `"chm"`, `"hlp"`, `"lit"`, `"kwaj"`, `"szdd"`,
  `"oab"`, `"install_shield"`.
- `Cabinet.parse(data)`, `Cabinet.search(data)`, `folders()`, `files()`,
  `extract_file(index)`, `extract_by_name(name)`, `append(other)`,
  `prepend(other)`.
- `Chm.parse(data)`, `files()`, `system_files()`, `extract(name)`,
  `extract_all()`.
- `Lit.parse(data)`, `files(use_manifest)`, `sections()`, `manifest()`,
  `extract(name)`, `section_data(section_id)`.
- `Hlp.parse(data)`, `format_name()`, `files()`, `extract(name)`,
  `extract_all()`, `topic_count()`, `topic_text(index)`.
- `InstallShield.open(path)` (a `data1.hdr`), `directories()`,
  `components()`, `file_groups()`, `files()`, `volume_count()`,
  `extract_file(index, output_path, compression=None)`,
  `extract_all(output_dir, compression=None)`,
  `test_file(index, compression=None)`, `test_all()`.
- `kwaj_parse`, `kwaj_extract`, `szdd_parse`, `szdd_extract`,
  `oab_decompress_full`, `oab_decompress_incremental`.

### `omnizip.extraction`

- `detect(data: bytes) -> str | None`
- `extract(data: bytes, source_name: str) -> list[tuple[str, bytes]]`
- `extract_recursive(data: bytes, source_name: str) -> list[tuple[str, bytes]]`

## License

MIT OR Apache-2.0.
