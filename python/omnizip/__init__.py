"""Omnizip — Microsoft container formats and nested-archive extraction.

Submodules:

- ``omnizip.cabriolet`` — Microsoft formats: CAB (none / MSZIP / LZX /
  Quantum / LZSS), CHM, HLP, LIT, KWAJ, SZDD, OAB, InstallShield.
- ``omnizip.excavate`` — single-level and recursive nested-archive
  extraction (zip, tar, gzip, xz, cpio, rpm, xar, OLE, CAB, 7z).
"""

from omnizip import cabriolet, excavate

__all__ = ["cabriolet", "excavate"]
