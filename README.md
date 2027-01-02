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
  `compress_directory` (bounded-memory streaming paths for gzip, deflate,
  zstd, bzip2, zip, tar and compressed tar; see the memory contract below),
  plus `compress_file_chunked` / `decompress_file_chunked` with an explicit
  memory budget.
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

# Explicit-budget chunked file compression (OZCK frames)
stats = omnizip.compress_file_chunked("input.txt", "input.ozck", codec="zstd",
                                      memory_budget=8 * 1024 * 1024)
omnizip.decompress_file_chunked("input.ozck", "restored.txt")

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
  - `.extract(output_dir, max_entry_size=None, max_total_size=None, max_ratio=None, max_entry_count=None) -> list[str]`
- `omnizip.extract_archive(path, output_dir, password=None, max_entry_size=None, max_total_size=None, max_ratio=None, max_entry_count=None, buffer_size=None) -> list[str]`
- `omnizip.list_archive(path, password=None) -> list[dict]`
- `omnizip.read_from_archive(path, entry, password=None) -> bytes`
- `omnizip.create_bytes(entries, format="zip") -> bytes` — `entries` is a
  `dict[str, bytes]` or a sequence of `(name, bytes)` pairs
- `omnizip.create_archive(path, entries, format=None) -> str`
- `omnizip.compress_file(input_path, output_path, codec=None, level=None) -> str`
- `omnizip.decompress_file(input_path, output_path, codec=None) -> str`
- `omnizip.compress_directory(input_dir, output_path, format=None) -> str`
- `omnizip.compress_file_chunked(input_path, output_path, codec="zstd", level=None, chunk_size=None, memory_budget=None, spill_to_disk=True) -> dict[str, int]`
- `omnizip.decompress_file_chunked(input_path, output_path, codec=None, chunk_size=None, memory_budget=None, spill_to_disk=True) -> dict[str, int]`
- `omnizip.list_formats() -> list[str]`

### Memory contract

File and archive helpers use the engine's bounded-memory streaming APIs
where the format supports them. Peak memory is a small constant
(independent of file and archive size) for these streaming paths:

| API | Streaming formats | Working set |
|---|---|---|
| `compress_file` | `gzip`, `deflate`, `zstd`, `bzip2`, `zip`, `tar` | 64 KiB copy buffer plus codec state; zstd/bzip2 emit 1 MiB frames, gzip one standard RFC 1952 member, deflate one streaming raw-DEFLATE block, zip/tar stream each entry through `ZipStreamWriter`/`TarStreamWriter` |
| `decompress_file` | `gzip`, `bzip2`, `zstd`, `deflate` | gzip reads at most 1 KiB compressed per step (≤ ~1 MiB expansion), bzip2 one 900 KiB block, zstd 8 MiB back-reference window plus block, deflate 32 KiB window; 64 KiB copy buffer |
| `compress_directory` | `zip`, `tar`, `tar.gz`, `tar.bz2` | `ZipStreamWriter` / `TarStreamWriter` stream each file with a 64 KiB copy buffer directly to the output file (zip retains only per-entry central-directory metadata); gzip / bzip2 use the streaming encoders with 1 MiB frames |
| `extract_archive` | `zip`, `tar`, `tar.gz`/`tgz`, `tar.bz2`/`tbz2`/`tbz`, `tar.zst`/`tzst`, single-file `gz`/`bz2`/`zst`/`xz`, `tar.xz` (bounded buffered fallback) | engine `extract_to_dir_with_options`: 64 KiB entry copy buffer (`buffer_size` override), 8 KiB tar input buffer, gzip 1 KiB compressed-input cap, bzip2 one 900 KiB block, zstd 8 MiB window; zip central-directory metadata plus per-entry streaming codec state |
| `compress_file_chunked` / `decompress_file_chunked` | any chunked-API codec (OZCK-framed) | explicit `chunk_size` (default 64 MiB) and `memory_budget` (default 256 MiB); frames that exceed the budget spill to tracked temp files, or fail with `spill_to_disk=False`; the returned `peak_memory_bytes` reports the accounted resident peak |

`compress_file` with `zstd` emits standard multi-frame zstd and `bzip2`
emits standard concatenated bzip2 streams; both are decoded by the
corresponding CLI tools as well as by `decompress_file`,
`omnizip.decompress` and `Archive`. gzip output is byte-identical to
`omnizip.compress(data, "gzip")`. Raw DEFLATE has no magic bytes or
filename convention, so pass `codec="deflate"` to `decompress_file` for
it.

Security bounds for `extract_archive` and `Archive.extract`: the engine's
`SecurityPolicy` defaults apply (`max_entry_size` 2 GiB, `max_total_size`
4 GiB, `max_ratio` 1000 with a 1 MiB grace floor, `max_entry_count`
100000; path traversal, absolute paths, drive letters, UNC paths,
symlink escapes, and duplicate / case-colliding entries are rejected).
Override the numeric caps with the optional keyword arguments
`max_entry_size`, `max_total_size`, `max_ratio`, `max_entry_count`;
`extract_archive(..., buffer_size=...)` sets the streaming copy buffer.
Streaming outputs are staged in a temporary sibling file and renamed over
the destination on success, so an in-place call or a mid-stream error
leaves the destination untouched.

#### One-shot (whole-input) paths

These APIs operate on in-memory `bytes` by design and hold the whole
input/output (and decoded payloads) in memory: `compress`, `decompress`,
`create_bytes`, `create_archive`, `list_archive`, `read_from_archive`,
`Archive.open` / `Archive.from_bytes` / `Archive.read` (byte-backed
reader), `extraction.extract`, `extraction.extract_recursive`, and the
format classes (`Cabinet`, `Chm`, `Hlp`, `Lit`, `InstallShield`).

`compress_file`, `decompress_file` and `compress_directory` fall back to
the one-shot path for codecs and containers without an engine streaming
wire path:

- Codecs one-shot in `compress_file` / `decompress_file`: `xz`, `lzma`,
  `lzma-alone`, `lzip`, `brotli`, `zlib`, `libdeflate`, `deflate64`,
  `lz4`, `lz4hc`, `snappy`, `ppmd7`, `ppmd8`, `zpaq`, `glza`, `fsst`,
  `ricepp`, `blosc`, `flac`. (The engine's LZ4 streaming framing differs
  from the one-shot size-prepended LZ4 block wire format and the LZMA
  streaming encoder/decoder buffers the whole stream, so those stay
  one-shot. For an explicit memory budget with these codecs use
  `compress_file_chunked` / `decompress_file_chunked`.)
- Containers one-shot: `7z`, `cpio`, `xar`, `iso`, `rpm`, `ole` in
  `compress_file` / `compress_directory`; `tar.xz` compression in
  `compress_directory` (one-shot XZ encoder). `extract_archive` streams
  `tar.xz` through the engine's bounded buffered fallback under the
  security-policy budget because the engine has no incremental XZ decoder.
- `extract_archive` falls back to the byte-backed archive reader when
  `password` is given (streaming extraction does not decrypt) or for
  formats outside the streaming extractor's set (e.g. 7z, rar4/rar5, cpio,
  xar, iso, rpm, ole).

`compress_file_chunked` / `decompress_file_chunked` use the engine's
`OZCK` v1 chunked container (deterministic header plus independently
compressed frames). It is an omnizip-specific framing for bounded-memory
file compression with any chunked-API codec (`zstd`, `bzip2`, `xz`/`lzma`,
`brotli`, `libdeflate`/`zlib`, `deflate64`, `lz4`/`lz4hc`, `snappy`,
`ppmd7`, `ppmd8`, `zpaq`, `glza`, `fsst`, `ricepp`, `blosc`, `flac`) and
is not readable by external single-stream tools; use `compress_file` for
standard `gzip`, `deflate`, `zstd`, `bzip2` and archive wire formats.
`decompress_file_chunked` reads the codec from the OZCK header when
`codec` is omitted. Statistics dict keys: `chunks`, `input_bytes`,
`output_bytes`, `plaintext_bytes`, `compressed_payload_bytes`,
`spilled_chunks`, `peak_memory_bytes`.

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

## Versioning

Omnizip uses [Semantic Versioning](https://semver.org/) per package. The
1.0.0 release is a lockstep release train: the Rust engine (`omnizip`),
Python, TypeScript and Ruby packages all publish `1.0.0` on engine `1.0.0`.

After 1.0.0, engine changes bump the engine version and every runtime
package that bundles the same engine. A runtime-only iteration bumps that
binding's patch version independently — for example Python `1.0.1` still
bundling engine `1.0.0`. The distribution metadata and SBOM record the exact
engine version, and `omnizip.__engine_version__` reports it at runtime
(`omnizip.__version__` reports the Python package version). Runtime
iteration numbers are never encoded in the package version: hyphenated
`{engine}-{runtime}` versions are SemVer pre-releases and four-part versions
such as `1.0.0.1` are not SemVer.

## License

MIT OR Apache-2.0.
