"""Microsoft container formats — CAB, CHM, HLP, LIT, KWAJ, SZDD, OAB, InstallShield."""

from omnizip._native import (
    Cabinet,
    Chm,
    Hlp,
    InstallShield,
    Lit,
    detect_microsoft as detect,
    kwaj_extract,
    kwaj_parse,
    oab_decompress_full,
    oab_decompress_incremental,
    szdd_extract,
    szdd_parse,
)

__all__ = [
    "Cabinet",
    "Chm",
    "Hlp",
    "InstallShield",
    "Lit",
    "detect",
    "kwaj_extract",
    "kwaj_parse",
    "oab_decompress_full",
    "oab_decompress_incremental",
    "szdd_extract",
    "szdd_parse",
]
