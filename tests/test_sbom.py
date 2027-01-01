"""Checks for the committed CycloneDX SBOM and its generator (scripts/)."""

import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
sys.path.insert(0, str(SCRIPTS))

import validate_sbom  # noqa: E402

SBOM = ROOT / "sbom" / "omnizip-py.cdx.json"
GENERATOR = SCRIPTS / "generate_sbom.py"
VALIDATOR = SCRIPTS / "validate_sbom.py"


class SbomTests(unittest.TestCase):
    def test_committed_sbom_is_valid_cyclonedx_1_5(self):
        document = json.loads(SBOM.read_text(encoding="utf-8"))
        self.assertEqual(validate_sbom.validate(document), [])
        self.assertEqual(document["bomFormat"], "CycloneDX")
        self.assertEqual(document["specVersion"], "1.5")

    def test_root_component_matches_project(self):
        document = json.loads(SBOM.read_text(encoding="utf-8"))
        root = document["metadata"]["component"]
        self.assertEqual(root["name"], "omnizip")
        self.assertEqual(root["purl"], f"pkg:pypi/omnizip@{root['version']}")
        names = {component["name"] for component in document["components"]}
        self.assertIn("omnizip", names)
        self.assertIn("pyo3", names)
        self.assertNotIn("omnizip-py", names)

    def test_generator_check_passes(self):
        committed = json.loads(SBOM.read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "sbom.cdx.json"
            result = subprocess.run(
                [
                    sys.executable,
                    str(GENERATOR),
                    "--check",
                    str(SBOM),
                    "--output",
                    str(out),
                ],
                cwd=ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            regenerated = json.loads(out.read_text(encoding="utf-8"))
            self.assertEqual(validate_sbom.validate(regenerated), [])
            self.assertEqual(
                [component["purl"] for component in regenerated["components"]],
                [component["purl"] for component in committed["components"]],
            )

    def test_validator_rejects_non_cyclonedx_documents(self):
        errors = validate_sbom.validate({"bomFormat": "SPDX", "specVersion": "2.3"})
        self.assertTrue(any("bomFormat" in error for error in errors))
        self.assertTrue(any("specVersion" in error for error in errors))

    def test_validator_cli_exit_status(self):
        result = subprocess.run(
            [sys.executable, str(VALIDATOR), str(SBOM)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        with tempfile.TemporaryDirectory() as tmp:
            bad = pathlib.Path(tmp) / "bad.json"
            bad.write_text(
                '{"bomFormat": "CycloneDX", "specVersion": "1.4"}',
                encoding="utf-8",
            )
            result = subprocess.run(
                [sys.executable, str(VALIDATOR), str(bad)],
                cwd=ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(result.returncode, 0)


if __name__ == "__main__":
    unittest.main()
