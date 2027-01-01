# Security assurance — omnizip Python wheels

- **Disclosure and advisories**: see `SECURITY.md` and the central
  [security advisories and CVD runbook](https://github.com/omnizip/omnizip-rs/blob/main/docs/security-advisories.md).
  Published advisories for this repository:
  <https://github.com/omnizip/omnizip-py/security/advisories>.
- **SBOM**: `sbom/omnizip-py.cdx.json` is a CycloneDX 1.5 inventory of the
  `omnizip` wheel: the Python package root (`pkg:pypi/omnizip@<version>`),
  any Python runtime dependencies declared under `[project].dependencies` in
  `pyproject.toml` (currently none), and the native PyO3/Rust extension
  components from the tracked `Cargo.lock` (`omnizip` engine crate, PyO3 and
  their dependencies; the local `omnizip-py` binding crate is the wheel root
  itself and is not repeated). `scripts/generate_sbom.py` regenerates it and
  `scripts/validate_sbom.py` validates the CycloneDX 1.5 structure;
  `.github/workflows/sbom.yml` runs both, checks the committed root component
  and uploads the SBOM artifact on release tags, relevant pull requests and
  manual dispatch. `tests/test_sbom.py` checks the committed file and
  generator in the regular unit-test suite.
- **Release provenance**: `release.yml` publishes the wheel matrix to PyPI
  with Trusted Publishing (OIDC) via `pypa/gh-action-pypi-publish`; PEP 740
  attestations are generated and uploaded automatically with the trusted
  publish. Every wheel in the PyPI Simple JSON API carries a `provenance` URL
  (`https://pypi.org/integrity/omnizip/<version>/<wheel>/provenance`) naming
  the `omnizip/omnizip-py` `release.yml` workflow. The cross-registry verifier
  `scripts/verify_release_provenance.py` in `omnizip-rs` checks all wheels
  and `.github/workflows/verify-provenance.yml` runs it on demand.
- **OpenSSF Scorecard**: `.github/workflows/scorecard.yml` runs the OpenSSF
  Scorecard analysis on `main`, weekly and on branch-protection changes and
  uploads SARIF to GitHub code scanning; results appear at
  <https://scorecard.dev/viewer/?uri=github.com/omnizip/omnizip-py> after the
  workflow first runs on `main`.
- **OSS-Fuzz**: the staged OSS-Fuzz project files for the shared Rust engine
  live in
  [`omnizip-rs/oss-fuzz`](https://github.com/omnizip/omnizip-rs/tree/main/oss-fuzz);
  OSS-Fuzz onboarding requires acceptance by the external `google/oss-fuzz`
  project and has not been submitted.

## Local verification

```bash
python3 scripts/generate_sbom.py --check sbom/omnizip-py.cdx.json --output /tmp/omnizip-py.cdx.json
python3 scripts/validate_sbom.py --min-components 1 sbom/omnizip-py.cdx.json
python3 -m unittest tests.test_sbom -v
```
