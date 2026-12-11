#!/usr/bin/env python3
"""Verify that packaged Linux ELF binaries do not require symbol versions newer than target ceilings.

Walks one or more files or directories, inspects every ELF binary/shared library's
`.gnu.version_r` (SHT_GNU_verneed) version-requirement table (covering both strong
and weak version references), and fails if any `GLIBC_*` (or optionally `GLIBCXX_*`,
`CXXABI_*`, `OPENSSL_*`, `GOMP_*`) requirement exceeds its configured ceiling or uses
a non-numeric version tag (such as `GLIBC_PRIVATE` or `GLIBC_ABI_*`).
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path
from typing import NamedTuple

ELF_MAGIC = b"\x7fELF"
SHT_GNU_VERNEED = 0x6FFFFFFE
PT_DYNAMIC = 2
VER_FLG_WEAK = 0x2

VERSION_TAG_SUFFIX_RE = re.compile(r"^(\d+)\.(\d+)(?:\.(\d+))?$")


class VersionRequirement(NamedTuple):
    soname: str
    version: str
    weak: bool


class VersionCeiling(NamedTuple):
    prefix: str
    max_tuple: tuple[int, int, int]
    max_label: str


def parse_version_tuple(raw: str, prefix: str = "GLIBC") -> tuple[int, int, int]:
    cleaned = raw.removeprefix(f"{prefix}_")
    m = VERSION_TAG_SUFFIX_RE.fullmatch(cleaned)
    if not m:
        raise ValueError(
            f"Invalid {prefix} version '{raw}' (expected e.g. '2.31' or '3.4.30')"
        )
    return (int(m.group(1)), int(m.group(2)), int(m.group(3) or 0))


def read_cstr(blob: bytes, offset: int) -> str:
    if offset < 0 or offset >= len(blob):
        return ""
    end = blob.find(b"\x00", offset)
    if end == -1:
        end = len(blob)
    return blob[offset:end].decode("utf-8", errors="replace")


def is_elf_file(path: Path) -> bool:
    try:
        with path.open("rb") as f:
            return f.read(4) == ELF_MAGIC
    except OSError:
        return False


def read_elf_verneed(path: Path) -> list[VersionRequirement]:
    data = path.read_bytes()
    if len(data) < 64 or data[:4] != ELF_MAGIC:
        raise ValueError(f"{path}: not a valid ELF file")

    ei_class = data[4]
    ei_data = data[5]
    if ei_class not in (1, 2):
        raise ValueError(f"{path}: unsupported ELF class {ei_class}")
    if ei_data == 1:
        endian = "<"
    elif ei_data == 2:
        endian = ">"
    else:
        raise ValueError(f"{path}: unsupported ELF endianness {ei_data}")

    if ei_class == 2:
        e_phoff, e_shoff = struct.unpack_from(f"{endian}QQ", data, 32)
        e_phentsize, e_phnum, e_shentsize, e_shnum = struct.unpack_from(
            f"{endian}HHHH", data, 54
        )
        sh_fmt = f"{endian}IIQQQQIIQQ"
    else:
        e_phoff, e_shoff = struct.unpack_from(f"{endian}II", data, 28)
        e_phentsize, e_phnum, e_shentsize, e_shnum = struct.unpack_from(
            f"{endian}HHHH", data, 42
        )
        sh_fmt = f"{endian}IIIIIIIIII"

    if e_shoff == 0 or e_shentsize == 0:
        has_dynamic = False
        if e_phoff and e_phentsize and e_phnum:
            for i in range(e_phnum):
                p_off = e_phoff + i * e_phentsize
                if p_off + 4 <= len(data):
                    (p_type,) = struct.unpack_from(f"{endian}I", data, p_off)
                    if p_type == PT_DYNAMIC:
                        has_dynamic = True
                        break
        if has_dynamic:
            raise ValueError(
                f"{path}: dynamically linked ELF has no section headers; cannot verify GLIBC versions"
            )
        return []

    if e_shnum == 0:
        # Extended section numbering: real count lives in section 0's sh_size.
        sec0 = struct.unpack_from(sh_fmt, data, e_shoff)
        e_shnum = sec0[5]

    sections = []
    for i in range(e_shnum):
        off = e_shoff + i * e_shentsize
        if off + struct.calcsize(sh_fmt) > len(data):
            raise ValueError(f"{path}: truncated section header table")
        sections.append(struct.unpack_from(sh_fmt, data, off))

    reqs: list[VersionRequirement] = []
    for sec in sections:
        sh_type = sec[1]
        if sh_type != SHT_GNU_VERNEED:
            continue
        sh_offset = sec[4]
        sh_size = sec[5]
        sh_link = sec[6]
        sh_info = sec[7]

        if sh_link >= len(sections):
            raise ValueError(f"{path}: invalid SHT_GNU_verneed string table link {sh_link}")
        strtab_sec = sections[sh_link]
        strtab = data[strtab_sec[4] : strtab_sec[4] + strtab_sec[5]]

        pos = sh_offset
        end = sh_offset + sh_size
        seen = 0
        while pos + 16 <= end and (sh_info == 0 or seen < sh_info):
            vn_version, vn_cnt, vn_file, vn_aux, vn_next = struct.unpack_from(
                f"{endian}HHIII", data, pos
            )
            if vn_version != 1:
                raise ValueError(f"{path}: unsupported Verneed version {vn_version}")
            soname = read_cstr(strtab, vn_file)

            aux_pos = pos + vn_aux
            for _ in range(vn_cnt):
                if aux_pos + 16 > end:
                    raise ValueError(f"{path}: truncated Vernaux entry")
                _vna_hash, vna_flags, _vna_other, vna_name, vna_next = struct.unpack_from(
                    f"{endian}IHHII", data, aux_pos
                )
                ver_name = read_cstr(strtab, vna_name)
                reqs.append(
                    VersionRequirement(
                        soname=soname,
                        version=ver_name,
                        weak=bool(vna_flags & VER_FLG_WEAK),
                    )
                )
                if vna_next == 0:
                    break
                aux_pos += vna_next

            seen += 1
            if vn_next == 0:
                break
            pos += vn_next

    return reqs


def find_offending_symbols(path: Path, bad_versions: set[str]) -> list[str]:
    objdump = shutil.which("objdump") or shutil.which("llvm-objdump")
    if not objdump or not bad_versions:
        return []
    try:
        proc = subprocess.run(
            [objdump, "-T", str(path)],
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError:
        return []
    if proc.returncode != 0:
        return []
    matches: list[str] = []
    for line in proc.stdout.splitlines():
        if any(ver in line for ver in bad_versions):
            matches.append(line.strip())
            if len(matches) >= 15:
                break
    return matches


def collect_elf_files(roots: list[Path]) -> list[tuple[Path, Path]]:
    found: list[tuple[Path, Path]] = []
    for root in roots:
        if not root.exists():
            raise FileNotFoundError(f"Path does not exist: {root}")
        if root.is_file():
            if is_elf_file(root):
                found.append((root, Path(root.name)))
            continue
        for dirpath, _dirnames, filenames in os.walk(root):
            for fn in sorted(filenames):
                p = Path(dirpath) / fn
                if p.is_symlink() or not p.is_file():
                    continue
                if is_elf_file(p):
                    found.append((p, p.relative_to(root)))
    found.sort(key=lambda item: str(item[1]))
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--max-glibc",
        required=True,
        help="Maximum allowed GLIBC version (e.g. 2.31 or 2.34)",
    )
    parser.add_argument(
        "--max-glibcxx",
        default=None,
        help="Optional maximum allowed GLIBCXX version (e.g. 3.4.30)",
    )
    parser.add_argument(
        "--max-cxxabi",
        default=None,
        help="Optional maximum allowed CXXABI version (e.g. 1.3.13)",
    )
    parser.add_argument(
        "--max-openssl",
        default=None,
        help="Optional maximum allowed OPENSSL version (e.g. 3.0.3)",
    )
    parser.add_argument(
        "--max-gomp",
        default=None,
        help="Optional maximum allowed GOMP version (e.g. 4.5)",
    )
    parser.add_argument(
        "--min-elfs",
        type=int,
        default=1,
        help="Minimum number of ELF files expected to be checked (default: 1)",
    )
    parser.add_argument(
        "paths",
        nargs="+",
        type=Path,
        help="ELF files or directories to scan recursively",
    )
    args = parser.parse_args()

    ceilings: list[VersionCeiling] = []
    for prefix, raw_val in (
        ("GLIBC", args.max_glibc),
        ("GLIBCXX", args.max_glibcxx),
        ("CXXABI", args.max_cxxabi),
        ("OPENSSL", args.max_openssl),
        ("GOMP", args.max_gomp),
    ):
        if raw_val is None:
            continue
        cleaned = raw_val.removeprefix(f"{prefix}_")
        ceilings.append(
            VersionCeiling(
                prefix=prefix,
                max_tuple=parse_version_tuple(raw_val, prefix),
                max_label=f"{prefix}_{cleaned}",
            )
        )

    limits_summary = ", ".join(f"<= {c.max_label}" for c in ceilings)

    elfs = collect_elf_files(args.paths)
    if len(elfs) < args.min_elfs:
        print(
            f"[glibc-check] ERROR: expected at least {args.min_elfs} ELF file(s), found {len(elfs)}",
            file=sys.stderr,
        )
        return 1

    failures = 0
    for abs_path, rel_path in elfs:
        try:
            reqs = read_elf_verneed(abs_path)
        except ValueError as err:
            print(f"[glibc-check] FAIL {rel_path}: {err}", file=sys.stderr)
            failures += 1
            continue

        offending: list[tuple[VersionRequirement, VersionCeiling]] = []
        seen_summary: list[str] = []

        for ceiling in ceilings:
            prefix_tag = f"{ceiling.prefix}_"
            matched_reqs = [r for r in reqs if r.version.startswith(prefix_tag)]
            max_seen_tuple: tuple[int, int, int] | None = None
            max_seen_label: str | None = None

            for req in matched_reqs:
                suffix = req.version.removeprefix(prefix_tag)
                m = VERSION_TAG_SUFFIX_RE.fullmatch(suffix)
                if not m:
                    offending.append((req, ceiling))
                    continue
                ver_tuple = (int(m.group(1)), int(m.group(2)), int(m.group(3) or 0))
                if max_seen_tuple is None or ver_tuple > max_seen_tuple:
                    max_seen_tuple = ver_tuple
                    max_seen_label = req.version
                if ver_tuple > ceiling.max_tuple:
                    offending.append((req, ceiling))

            if max_seen_label is not None or ceiling.prefix == "GLIBC":
                shown = max_seen_label or "none"
                seen_summary.append(f"{shown} (limit={ceiling.max_label})")

        if offending:
            failures += 1
            bad_desc = ", ".join(
                f"{r.version} ({r.soname}{', weak' if r.weak else ''}) > {c.max_label}"
                for r, c in offending
            )
            print(
                f"[glibc-check] FAIL {rel_path}: requires {bad_desc}",
                file=sys.stderr,
            )
            bad_vers = {r.version for r, _ in offending}
            syms = find_offending_symbols(abs_path, bad_vers)
            if syms:
                print("  offending dynamic symbols (first matches):", file=sys.stderr)
                for sym in syms:
                    print(f"    {sym}", file=sys.stderr)
        else:
            print(f"[glibc-check] OK   {rel_path}: {', '.join(seen_summary)}")

    if failures:
        print(
            f"[glibc-check] FAILED: {failures} of {len(elfs)} ELF file(s) exceed {limits_summary}",
            file=sys.stderr,
        )
        return 1

    print(f"[glibc-check] PASSED: all {len(elfs)} ELF file(s) satisfy {limits_summary}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
