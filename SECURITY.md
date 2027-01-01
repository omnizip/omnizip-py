# Security Policy

## Supported versions

Security fixes are provided for the latest published `omnizip` wheel release on the `0.21.x` line.

## Reporting a vulnerability

Do not open a public issue for an unpatched vulnerability.

Report suspected vulnerabilities through GitHub private vulnerability reporting on this repository:
https://github.com/omnizip/omnizip-py/security/advisories/new

Please include the wheel version, Python version/platform, a minimal reproducer or crafted input, and the expected impact.

Maintainers will acknowledge the report, investigate, and coordinate a fix and advisory through GitHub Security Advisories.

## Advisories and security assurance

- Advisories published for this repository:
  <https://github.com/omnizip/omnizip-py/security/advisories>
- CVD process, CVE response runbook and advisory feeds:
  <https://github.com/omnizip/omnizip-rs/blob/main/docs/security-advisories.md>
- SBOM, release provenance and OpenSSF Scorecard:
  [`docs/security-assurance.md`](docs/security-assurance.md)

## Scope

In scope: memory-safety bugs in the Rust extension, panics or unbounded resource consumption triggered by crafted archives or streams, extraction path/symlink escapes, and parser correctness issues with security impact.

Out of scope: vulnerabilities in third-party command-line tools used only by test suites, and non-security feature requests.
