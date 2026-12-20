# omnizip (Python)

Python bindings for [omnizip](https://github.com/omnizip/omnizip-rs) — robust
archive handling and compression backed by the pure-Rust engine:

- **`omnizip.cabriolet`** — Microsoft formats: CAB (none / MSZIP / LZX /
  Quantum / LZSS), CHM, HLP (QuickHelp + WinHelp), LIT, KWAJ, SZDD, OAB, and
  InstallShield cabinet sets.
- **`omnizip.excavate`** — single-level and recursive nested-archive
  extraction over zip, tar, gzip, xz, cpio, rpm, xar, OLE, CAB, 7z.

Precompiled abi3 wheels (`cp310-abi3`) are published for Linux (glibc and
musl, x86_64/aarch64 plus best-effort armv7/ppc64le/s390x/riscv64), macOS
(arm64/x86_64), and Windows (amd64/arm64). No compiler needed at install.

## Install

```sh
pip install omnizip
```

## Quick start

```python
from omnizip import cabriolet, excavate

data = open("simple_none.cab", "rb").read()
assert cabriolet.detect(data) == "cab"

cab = cabriolet.Cabinet.parse(data)
for name, size, folder in cab.files():
    print(name, size, folder)
content = cab.extract_file(0)

zip_data = open("hello.zip", "rb").read()
assert excavate.detect(zip_data) == "zip"
files = excavate.extract(zip_data, "hello.zip")        # [(path, bytes)]
nested = excavate.extract_recursive(zip_data, "hello.zip")
```

`omnizip.cabriolet` mirrors the former `cabriolet` package; `omnizip.excavate`
mirrors the former `excavate-rs` package. Both legacy distribution names are
superseded by `omnizip`.

## API

### `omnizip.cabriolet`

- `detect(data: bytes) -> str | None` — `"cab"`, `"chm"`, `"hlp"`, `"lit"`,
  `"kwaj"`, `"szdd"`, `"oab"`, `"install_shield"`.
- `Cabinet.parse(data)`, `Cabinet.search(data)`, `folders()`, `files()`,
  `extract_file(index)`, `extract_by_name(name)`, `append(other)`,
  `prepend(other)`.
- `Chm.parse(data)`, `files()`, `system_files()`, `extract(name)`,
  `extract_all()`.
- `Lit.parse(data)`, `files(use_manifest)`, `sections()`, `manifest()`,
  `extract(name)`, `section_data(section_id)`.
- `Hlp.parse(data)`, `format_name()`, `files()`, `extract(name)`,
  `extract_all()`, `topic_count()`, `topic_text(index)`.
- `InstallShield.open(path)` (a `data1.hdr`; volumes are read from the same
  directory), `directories()`, `components()`, `file_groups()`, `files()`,
  `volume_count()`, `extract_file(index, output_path, compression=None)`,
  `extract_all(output_dir, compression=None)`,
  `test_file(index, compression=None)`, `test_all()`.
- `kwaj_parse(data)`, `kwaj_extract(data)`, `szdd_parse(data)`,
  `szdd_extract(data)`, `oab_decompress_full(data)`,
  `oab_decompress_incremental(patch, base)`.

### `omnizip.excavate`

- `detect(data: bytes) -> str | None` — archive format of `data`
  (e.g. `"zip"`).
- `extract(data: bytes, source_name: str) -> list[tuple[str, bytes]]` —
  extract one level; nested archive entries stay raw leaf files.
- `extract_recursive(data: bytes, source_name: str) -> list[tuple[str, bytes]]` —
  expand nested archives in place, under a path named after the archive.

## License

MIT OR Apache-2.0.
