#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM for the omnizip Python wheels (Python 3.11+).

The wheel bundles a native PyO3 extension built from ``Cargo.lock`` (the
``omnizip`` engine crate, PyO3 and their dependencies). Python runtime
dependencies declared in ``pyproject.toml`` under ``[project].dependencies``
are included as PyPI components when present.

Usage:
    python3 scripts/generate_sbom.py \
        --pyproject pyproject.toml --cargo-lock Cargo.lock \
        --output sbom/omnizip-py.cdx.json --check sbom/omnizip-py.cdx.json
"""
from __future__ import annotations

import argparse
import datetime
import json
import os
import re
import sys
import tomllib
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_sbom import validate as validate_sbom  # noqa: E402

ROOT_CARGO_CRATE = "omnizip-py"
PEP508_RE = re.compile(
    r"^\s*([A-Za-z0-9][A-Za-z0-9._-]*)(?:\[[^\]]*\])?\s*([^;]*)(?:;.*)?$"
)


def timestamp() -> str:
    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch:
        moment = datetime.datetime.fromtimestamp(int(epoch), datetime.timezone.utc)
    else:
        moment = datetime.datetime.now(datetime.timezone.utc)
    return moment.replace(microsecond=0).isoformat().replace("+00:00", "Z")


def normalize_pypi_name(name: str) -> str:
    return re.sub(r"[-_.]+", "-", name).lower()


def parse_python_dependency(requirement: str) -> dict | None:
    match = PEP508_RE.match(requirement)
    if not match:
        return None
    name, specifier = match.group(1), (match.group(2) or "").strip()
    version = None
    if specifier.startswith("==") and not specifier.startswith("==="):
        candidate = specifier[2:].strip()
        if candidate and "," not in candidate and "*" not in candidate:
            version = candidate
    canonical = normalize_pypi_name(name)
    purl = f"pkg:pypi/{canonical}@{version}" if version else f"pkg:pypi/{canonical}"
    component = {
        "type": "library",
        "bom-ref": purl,
        "name": canonical,
        "purl": purl,
    }
    if version:
        component["version"] = version
    if not version and specifier:
        component["properties"] = [
            {"name": "omnizip:declared-requirement", "value": specifier}
        ]
    return component


def parse_cargo_lock(text: str) -> list[dict[str, str]]:
    packages: list[dict[str, str]] = []
    current: dict[str, str] | None = None
    for line in text.splitlines():
        line = line.strip()
        if line == "[[package]]":
            if current:
                packages.append(current)
            current = {}
        elif current is not None and " = " in line:
            key, value = line.split(" = ", 1)
            if key in ("name", "version", "source", "checksum"):
                current[key] = value.strip('"')
    if current:
        packages.append(current)
    return packages


def load_project(pyproject: Path) -> dict:
    if not pyproject.exists():
        raise SystemExit(f"missing {pyproject}")
    data = tomllib.loads(pyproject.read_text(encoding="utf-8"))
    project = data.get("project")
    if not isinstance(project, dict):
        raise SystemExit(f"{pyproject} has no [project] table")
    return project


def build_sbom(args: argparse.Namespace) -> dict:
    project = load_project(Path(args.pyproject))
    root_name = project["name"]
    root_version = project["version"]
    root_purl = f"pkg:pypi/{normalize_pypi_name(root_name)}@{root_version}"

    components = []
    seen: set[str] = set()

    def add_component(component: dict) -> None:
        purl = component.get("purl")
        if not purl or purl == root_purl or purl in seen:
            return
        seen.add(purl)
        components.append(component)

    for requirement in project.get("dependencies", []) or []:
        component = parse_python_dependency(requirement)
        if component is None:
            raise SystemExit(f"cannot parse Python dependency {requirement!r}")
        add_component(component)

    cargo_lock = Path(args.cargo_lock)
    if not cargo_lock.exists():
        raise SystemExit(f"missing {cargo_lock}")
    cargo_packages = parse_cargo_lock(cargo_lock.read_text(encoding="utf-8"))

    engine_version = None
    for pkg in sorted(
        cargo_packages, key=lambda p: (p.get("name", ""), p.get("version", ""))
    ):
        name, version = pkg.get("name"), pkg.get("version")
        if not name or not version or name == ROOT_CARGO_CRATE:
            continue
        if name == "omnizip":
            engine_version = version
        add_component(
            {
                "type": "library",
                "bom-ref": f"pkg:cargo/{name}@{version}",
                "name": name,
                "version": version,
                "purl": f"pkg:cargo/{name}@{version}",
            }
        )

    components.sort(
        key=lambda component: (
            component["name"],
            component.get("version", ""),
            component["purl"],
        )
    )
    seed = f"{root_name}@{root_version}:" + ",".join(
        component["bom-ref"] for component in components
    )
    serial = uuid.uuid5(uuid.NAMESPACE_URL, seed)

    properties = [
        {
            "name": "omnizip:sbom-scope",
            "value": "Python wheel runtime dependencies from pyproject.toml + native PyO3/Rust extension crates from Cargo.lock",
        }
    ]
    if engine_version:
        properties.append(
            {
                "name": "omnizip:engine-crate",
                "value": f"pkg:cargo/omnizip@{engine_version}",
            }
        )

    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{serial}",
        "version": 1,
        "metadata": {
            "timestamp": timestamp(),
            "tools": [
                {
                    "vendor": "Omnizip",
                    "name": "scripts/generate_sbom.py",
                    "version": "1",
                }
            ],
            "component": {
                "type": "application",
                "bom-ref": root_purl,
                "name": root_name,
                "version": root_version,
                "purl": root_purl,
            },
            "properties": properties,
        },
        "components": components,
    }


def python_dependency_names(pyproject: Path) -> list[str]:
    project = load_project(pyproject)
    names = []
    for requirement in project.get("dependencies", []) or []:
        match = PEP508_RE.match(requirement)
        if match:
            names.append(normalize_pypi_name(match.group(1)))
    return sorted(names)


def check_committed(path: Path, expected: dict, runtime_deps: list[str], strict: bool) -> list[str]:
    errors: list[str] = []
    try:
        committed = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return [f"cannot read committed SBOM {path}: {exc}"]
    for error in validate_sbom(committed):
        errors.append(f"committed SBOM: {error}")
    if not isinstance(committed, dict):
        return errors
    want_root = expected["metadata"]["component"]
    got_root = (committed.get("metadata") or {}).get("component") or {}
    for key in ("name", "version", "purl", "bom-ref"):
        if got_root.get(key) != want_root.get(key):
            errors.append(
                f"committed root component {key} is {got_root.get(key)!r}, "
                f"expected {want_root.get(key)!r} (regenerate the SBOM)"
            )
    got_components = [c for c in committed.get("components", []) if isinstance(c, dict)]
    got_names = {c.get("name") for c in got_components}
    missing_deps = [name for name in runtime_deps if name not in got_names]
    if missing_deps:
        errors.append(f"committed SBOM is missing Python dependencies: {missing_deps}")
    want_cargo = {c["purl"] for c in expected["components"] if c["purl"].startswith("pkg:cargo/")}
    got_cargo = {
        c.get("purl") for c in got_components if str(c.get("purl", "")).startswith("pkg:cargo/")
    }
    if want_cargo != got_cargo:
        missing = sorted(want_cargo - got_cargo)
        extra = sorted(got_cargo - want_cargo)
        if missing:
            errors.append(f"committed SBOM is missing Rust components: {missing[:10]}")
        if extra:
            errors.append(f"committed SBOM has stale Rust components: {extra[:10]}")
    if strict:
        want_purls = {c["purl"] for c in expected["components"]}
        got_purls = {c.get("purl") for c in got_components}
        if want_purls != got_purls:
            errors.append("committed SBOM component set differs from the generated inventory")
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pyproject", default="pyproject.toml")
    parser.add_argument("--cargo-lock", default="Cargo.lock")
    parser.add_argument("--output", default="sbom/omnizip-py.cdx.json")
    parser.add_argument("--check", default=None)
    parser.add_argument("--strict-check", action="store_true")
    args = parser.parse_args(argv)

    sbom = build_sbom(args)
    errors = validate_sbom(sbom)
    if errors:
        for error in errors:
            print(f"generated SBOM invalid: {error}", file=sys.stderr)
        return 1

    if args.check:
        runtime_deps = python_dependency_names(Path(args.pyproject))
        failures = check_committed(Path(args.check), sbom, runtime_deps, args.strict_check)
        if failures:
            for failure in failures:
                print(f"check failed: {failure}", file=sys.stderr)
            return 1
        print(f"checked committed SBOM: {args.check}")

    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(sbom, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {out} ({len(sbom['components'])} components)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
