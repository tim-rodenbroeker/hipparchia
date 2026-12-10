#!/usr/bin/env python3
"""Fetch, verify, and assemble a minimal bundled `llama-server` for Hipparchia Editor.

Downloads the pinned llama.cpp release archive from `llama-manifest.toml`, verifies
its SHA-256 digest before extraction, extracts only `llama-server` plus its required
shared libraries and license text into `<dest>/llama/`, and reports the size added.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import shutil
import sys
import tarfile
import urllib.request
import zipfile
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # pragma: no cover - Python < 3.11 fallback
    tomllib = None


SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_MANIFEST = SCRIPT_DIR / "llama-manifest.toml"
MIT_LICENSE_SRC = SCRIPT_DIR / "llama-LICENSE.txt"


def load_toml(path: Path) -> dict:
    raw = path.read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(raw)

    root: dict = {}
    current = root
    for line in raw.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped.startswith("[") and stripped.endswith("]"):
            current = root
            for part in stripped[1:-1].split("."):
                current = current.setdefault(part.strip(), {})
        elif "=" in stripped:
            k, v = stripped.split("=", 1)
            k = k.strip()
            v = v.strip()
            if v.startswith('"') and v.endswith('"'):
                v = v[1:-1]
            current[k] = v
    return root


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def download_and_verify(url: str, expected_sha256: str, cache_dir: Path) -> Path:
    cache_dir.mkdir(parents=True, exist_ok=True)
    filename = url.rsplit("/", 1)[-1]
    dest = cache_dir / filename

    if dest.is_file():
        actual = sha256_file(dest)
        if actual == expected_sha256:
            print(f"[llama cache hit] {filename} ({dest.stat().st_size / 1024 / 1024:.2f} MiB)")
            return dest
        print(f"[llama cache stale] {filename}: digest mismatch, re-downloading", file=sys.stderr)
        dest.unlink()

    tmp_dest = cache_dir / f"{filename}.part"
    print(f"[llama download]  {url}")
    req = urllib.request.Request(url, headers={"User-Agent": "hipparchia-editor-packager/1.0"})
    with urllib.request.urlopen(req) as resp, tmp_dest.open("wb") as out:
        shutil.copyfileobj(resp, out, length=1024 * 1024)

    actual = sha256_file(tmp_dest)
    if actual != expected_sha256:
        tmp_dest.unlink(missing_ok=True)
        raise RuntimeError(
            f"SHA-256 verification failed for {filename}!\n"
            f"  expected: {expected_sha256}\n"
            f"  actual:   {actual}"
        )

    tmp_dest.replace(dest)
    print(f"[llama verified]  {filename} ({dest.stat().st_size / 1024 / 1024:.2f} MiB)")
    return dest


def keep_member(name: str, host: str) -> bool:
    if "apple-darwin" in host:
        if name in ("llama-server", "LICENSE"):
            return True
        # macOS libllama links libggml-rpc directly, so keep all libggml* dylibs.
        return name.startswith(
            ("libllama-server-impl", "libllama-common", "libllama.", "libmtmd", "libggml")
        )
    if "linux" in host:
        if name in ("llama-server", "LICENSE"):
            return True
        return (
            name.startswith(
                ("libllama-server-impl", "libllama-common", "libllama.", "libmtmd", "libggml")
            )
            and "rpc" not in name
        )
    if "windows" in host:
        if name in ("llama-server.exe", "LICENSE", "LICENSE-LLVM-OpenMP", "libomp.dll"):
            return True
        return (
            name.endswith(".dll")
            and name.startswith(
                ("llama-server-impl", "llama-common", "llama.", "mtmd.", "ggml")
            )
            and "rpc" not in name
        )
    return False


def extract_tar_gz(archive_path: Path, host: str, llama_dir: Path) -> int:
    count = 0
    with tarfile.open(archive_path, "r:gz") as tf:
        for member in tf.getmembers():
            if member.isdir():
                continue
            name = Path(member.name).name
            if not keep_member(name, host):
                continue
            target_path = llama_dir / name
            if member.issym():
                if target_path.exists() or target_path.is_symlink():
                    target_path.unlink()
                os.symlink(member.linkname, target_path)
                count += 1
            elif member.isfile():
                with tf.extractfile(member) as src, target_path.open("wb") as dst:
                    shutil.copyfileobj(src, dst)
                mode = member.mode & 0o777
                if os.name != "nt" and mode:
                    os.chmod(target_path, mode)
                count += 1
    return count


def extract_zip(archive_path: Path, host: str, llama_dir: Path) -> int:
    count = 0
    with zipfile.ZipFile(archive_path, "r") as zf:
        for info in zf.infolist():
            if info.is_dir():
                continue
            name = Path(info.filename).name
            if not keep_member(name, host):
                continue
            target_path = llama_dir / name
            with zf.open(info, "r") as src, target_path.open("wb") as dst:
                shutil.copyfileobj(src, dst)
            count += 1
    return count


def dir_size_bytes(path: Path) -> int:
    total = 0
    for root, _, files in os.walk(path):
        for fn in files:
            p = Path(root) / fn
            if not p.is_symlink():
                total += p.stat().st_size
    return total


def default_cache_dir(dest: Path) -> Path:
    resolved = dest.resolve()
    if (
        resolved.name == "Resources"
        and resolved.parent.name == "Contents"
        and resolved.parent.parent.suffix == ".app"
    ):
        return resolved.parent.parent.parent / ".toolchain-cache"
    return resolved.parent / ".toolchain-cache"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--host",
        required=True,
        help="Target host triple (e.g. aarch64-apple-darwin, x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu)",
    )
    parser.add_argument(
        "--dest",
        required=True,
        type=Path,
        help="Destination resources directory; creates <dest>/llama/",
    )
    parser.add_argument(
        "--manifest",
        type=Path,
        default=DEFAULT_MANIFEST,
        help=f"Path to llama-manifest.toml (default: {DEFAULT_MANIFEST})",
    )
    parser.add_argument(
        "--cache-dir",
        type=Path,
        default=None,
        help="Optional directory to cache downloaded llama.cpp release archives",
    )
    args = parser.parse_args()

    manifest = load_toml(args.manifest)
    llama_tag = manifest["llama_tag"]
    hosts = manifest["hosts"]
    if args.host not in hosts:
        supported = ", ".join(sorted(hosts))
        raise SystemExit(f"Unsupported host triple '{args.host}'. Supported: {supported}")

    host_cfg = hosts[args.host]
    cache_dir = args.cache_dir or default_cache_dir(args.dest)
    archive = download_and_verify(host_cfg["url"], host_cfg["sha256"], cache_dir)

    llama_dir = args.dest / "llama"
    if llama_dir.exists():
        shutil.rmtree(llama_dir)
    llama_dir.mkdir(parents=True, exist_ok=True)

    if archive.name.endswith(".zip"):
        n_files = extract_zip(archive, args.host, llama_dir)
    else:
        n_files = extract_tar_gz(archive, args.host, llama_dir)

    # Always include llama.cpp's MIT license text (Windows release zips omit LICENSE).
    license_dest = llama_dir / "LICENSE"
    if not license_dest.is_file():
        if not MIT_LICENSE_SRC.is_file():
            raise RuntimeError(f"Expected llama.cpp MIT license at {MIT_LICENSE_SRC}")
        shutil.copy2(MIT_LICENSE_SRC, license_dest)
        n_files += 1

    exe_ext = ".exe" if "windows" in args.host else ""
    server_bin = llama_dir / f"llama-server{exe_ext}"
    if not server_bin.is_file():
        raise RuntimeError(f"Expected bundled llama-server binary missing: {server_bin}")
    if os.name != "nt":
        os.chmod(server_bin, 0o755)

    raw_bytes = dir_size_bytes(llama_dir)
    size_mib = raw_bytes / 1024 / 1024
    (llama_dir / "llama-info.txt").write_text(
        f"llama_tag={llama_tag}\nhost={args.host}\nbackend={host_cfg['backend']}\nraw_bytes={raw_bytes}\n",
        encoding="utf-8",
    )
    print(
        f"[llama assembled] llama.cpp {llama_tag} ({args.host}, {host_cfg['backend']}): "
        f"{n_files} files, {size_mib:.2f} MiB uncompressed"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
