# Free-threaded Python support plan (`cp314-cp314t` and `abi3t`)

Status: **cp314-cp314t wheels are built and publishable** for Linux
x86_64, Linux aarch64, macOS arm64, macOS x86_64 and Windows x64 through
`.github/workflows/wheels.yml`; the release workflow publishes and audits
them alongside the GIL-enabled `cp310-abi3` wheels. This page also
records the migration path to the PEP 803 free-threaded stable ABI
(`abi3t`) for CPython 3.15, which remains a future interpreter target
rather than a currently published wheel family.

## Why `cp310-abi3` does not cover free-threaded builds

Python 3.13 introduced the free-threaded build (`cp313t`, extended as
`cp314t`), which uses a different object layout and ABI. `pip` will not
install the existing `cp310-abi3` wheel on a free-threaded interpreter;
`cp314-cp314t` wheels must be built against a CPython 3.14t interpreter.
PEP 803 defines a new stable free-threaded ABI (`abi3t`) for CPython
3.15 (`cp315-abi3.abi3t`).

## Current configuration and binding audit

- `Cargo.toml` pins `pyo3 = "0.30"` (resolved to 0.30.1 in
  `Cargo.lock`) and declares the `extension-module` feature as
  `["pyo3/extension-module", "pyo3/abi3-py310"]`;
  `pyproject.toml` repeats those features for maturin.
- PyO3 0.30 supports free-threaded CPython (since 0.23). The free-threaded
  wheel build must omit the `pyo3/abi3-py310` feature; otherwise PyO3
  builds the stable ABI wheel instead of a version-specific
  free-threaded extension. The CI build step removes `abi3-py310` from
  the temporary maturin feature list and produces a `cp314-cp314t` wheel.
- PyO3 0.30 defaults `#[pymodule]` to `gil_used = false`, so the module
  declares `Py_MOD_GIL_NOT_USED` (the `#[pymodule]` declarations in
  `src/lib.rs` carry no `gil_used = true` opt-out). Importing the
  extension must therefore leave the GIL disabled under
  `PYTHON_GIL=0` / `-X gil=0`.
- The crate forbids `unsafe_code` (`[lints.rust] unsafe_code =
  "forbid"`), and the binding holds no global mutable state: the API
  functions take `&[u8]`/local values and return new `PyBytes`; the
  archive classes are PyO3 `#[pyclass]` values whose mutable methods
  take `&mut self` (borrow-checked per object). No lazy `static` or
  cross-call cache is present.
- PyO3 0.30.1 exposes the PEP 803 free-threaded stable-ABI features
  `abi3t` and `abi3t-py315` (in both `pyo3` and `pyo3-ffi`), which is
  the basis of the 3.15 plan below.

## Capability tests added in this repository

- `scripts/free_threaded_smoke.py` — run on a free-threaded interpreter
  with the GIL disabled. It fails unless `Py_GIL_DISABLED == 1`,
  `sys._is_gil_enabled()` is false before and after importing `omnizip`,
  and 16 concurrent tasks across `zstd`, `xz`, `brotli`, `gzip`, `lz4`,
  `snappy` and `deflate` plus a ZIP archive round-trip all succeed
  without re-enabling the GIL.
- `tests/test_free_threaded.py` — runs in the normal `unittest` suite on
  every interpreter. `ConcurrentCorrectnessTests` always runs and checks
  thread-safe deterministic compression and archive round-trips;
  `FreeThreadedTests` runs only when `Py_GIL_DISABLED == 1` and asserts
  the GIL stays disabled through import and concurrent work.

Commands:

```bash
# build a cp314-cp314t wheel with an existing free-threaded interpreter
maturin build --release --out dist -i /path/to/python3.14t
# expect: dist/omnizip-<version>-cp314-cp314t-<platform>.whl
# (no abi3 tag; the abi3-py310 feature is ignored on a free-threaded host)

python3.14t -m pip install --reinstall dist/omnizip-*-cp314-cp314t-*.whl
PYTHON_GIL=0 python3.14t -X gil=0 scripts/free_threaded_smoke.py
PYTHON_GIL=0 python3.14t -X gil=0 -m unittest tests.test_free_threaded -v
```

## Local verification (2026-12-31)

Built with maturin 1.14.1, PyO3 0.30.1 and CPython 3.14.11
free-threaded (`Py_GIL_DISABLED=1`, GIL disabled) on macOS arm64:

- `maturin build --release --out dist -i .../bin/python3.14t` produced
  `omnizip-0.21.160-cp314-cp314t-macosx_11_0_arm64.whl`.
- Installing that wheel in a fresh 3.14t venv and importing `omnizip`
  left `sys._is_gil_enabled()` false.
- `scripts/free_threaded_smoke.py` printed
  `free-threaded smoke ok: omnizip 0.21.160, Python 3.14.11, 4 threads,
  GIL disabled` (exit 0).
- `python -m unittest tests.test_free_threaded -v` ran 5 tests, all
  passed (both `ConcurrentCorrectnessTests` and the three
  `FreeThreadedTests` GIL-disabled assertions).

Local verification confirmed the macOS arm64 build/test path; the CI jobs
now exercise Linux x86_64/aarch64, macOS arm64/x86_64 and Windows x64
with the same assertions and publish through the normal release
workflow.

## `abi3t` (CPython 3.15)

PyO3 0.30.1 exposes the PEP 803 `abi3t` features (`abi3t` and
`abi3t-py315`). A `cp315-cp315-abi3.abi3t` wheel requires a CPython 3.15
build and the corresponding `pyo3/abi3t-py315` feature; Python 3.15 has
not been released, so no abi3t wheel is published yet. When a 3.15
interpreter is available, build with `maturin build --release --out dist
-i /path/to/python3.15t --features pyo3/abi3t-py315` (or enable the
feature in a release-job matrix entry) and keep the same free-threaded
smoke assertions. The `cp310-abi3` and `cp314-cp314t` families remain the
published distributions.

## `cp314-cp314t` wheel jobs in CI

`.github/workflows/wheels.yml` contains the `build-freethreaded` and
`smoke-freethreaded` jobs. They use `actions/setup-python@v5` with
`python-version: "3.14t"`, build with maturin, assert the
`cp314-cp314t` tag, and smoke-test the installed wheel with the GIL
disabled on all five platforms. The jobs are separate from the
`cp310-abi3` cross-build legs because the free-threaded build needs a
3.14t interpreter. The original job shape was:

```yaml
  build-freethreaded:
    name: Build ${{ matrix.dist }} cp314-cp314t wheel
    runs-on: ${{ matrix.os }}
    strategy:
      fail-fast: false
      matrix:
        include:
          - { os: ubuntu-22.04, dist: manylinux-x86_64 }
          - { os: ubuntu-24.04-arm, dist: manylinux-aarch64 }
          - { os: macos-15, dist: macos-arm64 }
          - { os: macos-15-intel, dist: macos-x86_64 }
          - { os: windows-2025, dist: win-amd64 }
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
      - uses: actions/setup-python@v5
        with:
          python-version: "3.14t"
      - run: python -m pip install maturin
      - run: maturin build --release --out dist
      - name: Assert the cp314-cp314t wheel tag
        shell: bash
        run: |
          ls dist/*.whl
          for wheel in dist/*.whl; do
            case "$wheel" in
              *-cp314-cp314t-*.whl) ;;
              *) echo "unexpected wheel tag: $wheel"; exit 1 ;;
            esac
          done
      - uses: actions/upload-artifact@v4
        with:
          name: wheels-${{ matrix.dist }}-cp314t
          path: dist/*.whl
          if-no-files-found: error
```

Add a matching smoke job on `python-version: "3.14t"` that downloads the
`wheels-*-cp314t` artifact, installs it with `--only-binary`, asserts
`sysconfig.get_config_var("Py_GIL_DISABLED") == 1` and
`not sys._is_gil_enabled()`, and runs:

```bash
PYTHON_GIL=0 python -X gil=0 scripts/free_threaded_smoke.py
PYTHON_GIL=0 python -X gil=0 -m unittest discover -s tests -v
```

Checklist before enabling:

1. Confirm the Linux job produces a PyPI-acceptable `manylinux` tag (maturin
   audits glibc compatibility on the native runner; verify the wheel name
   rather than assuming `manylinux2014`). If the native runner tag is not
   portable enough, switch the Linux legs to a manylinux container that
   provides a 3.14t interpreter.
2. Confirm `actions/setup-python@v5` resolves `3.14t` for all matrix
   platforms (including Windows amd64) and record the exact wheel tags
   produced.
3. Keep the `cp310-abi3` legs unchanged; both wheel families can be
   published for the same release.
4. Extend the `audit` required-tag list in `release.yml` with the
   observed `cp314-cp314t` tags only after the first successful wheel
   run, so releases fail loudly if a free-threaded wheel goes missing.
5. Extend coverage to the remaining platforms (musl, armv7, i686,
   ppc64le, s390x, riscv64, Windows arm64) only after the first matrix
   is green; those need cross/manylinux free-threaded toolchains and
   platform-specific setup-python free-threaded assets.

Blockers / not yet verified: Linux and Windows free-threaded build legs
have not been run in this branch; `wheels.yml` triggers on pull-request
changes to `Cargo.toml`, `pyproject.toml`, `src/**`, `python/**` and
itself, so a new job must be validated before landing to avoid turning
every such PR red. Until then no free-threaded wheel is published and
the README support matrix marks free-threaded builds as not supported.

## `abi3t` migration plan (CPython 3.15+, PEP 803)

When CPython 3.15 ships the free-threaded stable ABI:

1. Verify the maturin release in use produces PEP 803 `abi3t` wheel
   tags and supports PyO3's `abi3t-py315` feature; pin the maturin floor
   only after a local build.
2. Add a dedicated build feature/config rather than changing the
   existing GIL-enabled wheel: the current `extension-module` feature
   hardcodes `pyo3/abi3-py310`. Build the free-threaded stable-ABI wheel
   with `pyo3/extension-module` + `pyo3/abi3t-py315` (PyO3 0.30.1
   provides both `abi3t` and `abi3t-py315`), e.g. via a separate maturin
   feature selection or a dedicated `Cargo.toml` feature such as
   `abi3t = ["pyo3/extension-module", "pyo3/abi3t-py315"]` passed to
   `maturin build --features ...`.
3. Publish the `cp315-abi3.abi3t` wheel alongside `cp310-abi3` (and
   alongside `cp314-cp314t` until 3.14t is no longer relevant). The
   3.15t interpreter can then use the stable-ABI wheel; 3.14t keeps the
   version-specific wheel.
4. Keep `requires-python = ">=3.10"` and all dependency constraints
   unchanged unless the owner decides otherwise; `abi3t` only adds
   free-threaded coverage, it does not raise the supported minimum.
5. Extend the release audit and smoke jobs to install the `abi3t` wheel
   on 3.15t with `PYTHON_GIL=0` and run the same smoke + unit tests.

Blockers: CPython 3.15 free-threaded binaries and wheel-tag support in
maturin/PyO3 tooling must exist and be validated first; do not publish
an `abi3t` wheel based on an RC-only toolchain without a 3.15t smoke.

## Website and release notes

The website Python/supported-versions page lives in
`omnizip.github.io` and is not edited from this repository. Once a
free-threaded wheel is published through `release.yml`, update that page
and the README matrix together with the observed wheel tags; this
repository intentionally makes no free-threaded support claim before
that release.
