#!/usr/bin/env python3
"""Fetch, verify, and assemble a minimal bundled Rust toolchain for Hipparchia Editor.

Downloads rustc, cargo, and rust-std (wasm32-unknown-unknown only) from the official
Rust dist server using the pinned versions and SHA-256 digests in toolchain-manifest.toml,
verifies every archive before extraction, trims unused developer/host components
(rustdoc, debug symbols, man pages, host sanitizers, non-wasm linkers), and copies the
workspace `crates/hipparchia-sketch` crate alongside the toolchain for offline builds.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import shutil
import sys
import tarfile
import urllib.request
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # pragma: no cover - Python < 3.11 fallback
    tomllib = None


SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_MANIFEST = SCRIPT_DIR / "toolchain-manifest.toml"
REPO_ROOT = SCRIPT_DIR.parents[2]
SKETCH_CRATE_SRC = REPO_ROOT / "crates" / "hipparchia-sketch"

LICENSE_FILES = {
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "COPYRIGHT",
    "LICENSE-THIRD-PARTY",
}


def load_toml(path: Path) -> dict:
    raw = path.read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(raw)

    # Minimal fallback parser for simple key = "value" and [section] tables.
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
            print(f"[cache hit] {filename} ({dest.stat().st_size / 1024 / 1024:.2f} MiB)")
            return dest
        print(f"[cache stale] {filename}: digest mismatch, re-downloading", file=sys.stderr)
        dest.unlink()

    tmp_dest = cache_dir / f"{filename}.part"
    print(f"[download]  {url}")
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
    print(f"[verified]  {filename} ({dest.stat().st_size / 1024 / 1024:.2f} MiB)")
    return dest


def keep_rustc_member(rel: str, host: str) -> bool:
    if rel.startswith(("share/", "etc/", "libexec/", "lib/rustlib/etc/")):
        return False
    if rel.endswith(".pdb"):
        return False
    if "librustc-stable_rt." in rel:
        return False

    name = rel.rsplit("/", 1)[-1]
    if rel.startswith("bin/"):
        if name in ("rustc", "rustc.exe"):
            return True
        # On Windows, rustc_driver-*.dll lives in bin/.
        if name.startswith("rustc_driver-") and name.endswith(".dll"):
            return True
        return False

    if rel.startswith("lib/"):
        if rel.startswith(f"lib/rustlib/{host}/bin/"):
            # Keep only the wasm-capable lld binaries needed for wasm32-unknown-unknown.
            allowed_bin = {
                f"lib/rustlib/{host}/bin/rust-lld",
                f"lib/rustlib/{host}/bin/rust-lld.exe",
                f"lib/rustlib/{host}/bin/gcc-ld/wasm-ld",
                f"lib/rustlib/{host}/bin/gcc-ld/wasm-ld.exe",
            }
            return rel in allowed_bin
        # Keep only the core runtime shared libraries (libLLVM.*, librustc_driver-*);
        # skip compiler-build proc-macro dylibs shipped in some rustc archives.
        if "/" not in rel[len("lib/") :]:
            return name.startswith(("libLLVM", "librustc_driver-"))
        return False

    return False


def keep_cargo_member(rel: str) -> bool:
    return rel in ("bin/cargo", "bin/cargo.exe")


def keep_rust_std_member(rel: str, wasm_target: str) -> bool:
    return rel.startswith(f"lib/rustlib/{wasm_target}/")


def extract_component(
    archive_path: Path,
    component_dir: str,
    dest_root: Path,
    keep_fn,
) -> int:
    count = 0
    with tarfile.open(archive_path, "r:xz") as tf:
        for member in tf.getmembers():
            parts = member.name.split("/")
            if len(parts) == 2 and parts[1] in LICENSE_FILES and member.isfile():
                lic_dest = dest_root / "share" / "licenses" / component_dir / parts[1]
                lic_dest.parent.mkdir(parents=True, exist_ok=True)
                with tf.extractfile(member) as src, lic_dest.open("wb") as dst:
                    shutil.copyfileobj(src, dst)
                continue

            if len(parts) < 3 or parts[1] != component_dir:
                continue

            rel = "/".join(parts[2:])
            if not rel or rel == "manifest.in" or member.isdir():
                continue
            if not keep_fn(rel):
                continue

            target_path = dest_root / rel
            target_path.parent.mkdir(parents=True, exist_ok=True)

            if member.issym():
                if target_path.exists() or target_path.is_symlink():
                    target_path.unlink()
                os.symlink(member.linkname, target_path)
                count += 1
            elif member.isfile():
                with tf.extractfile(member) as src, target_path.open("wb") as dst:
                    shutil.copyfileobj(src, dst)
                # Preserve executable bits on Unix.
                mode = member.mode & 0o777
                if os.name != "nt" and mode:
                    os.chmod(target_path, mode)
                count += 1
    return count


def copy_sketch_crate(dest_resources: Path) -> None:
    if not (SKETCH_CRATE_SRC / "Cargo.toml").is_file():
        raise RuntimeError(f"Expected hipparchia-sketch crate at {SKETCH_CRATE_SRC}")

    dest_crate = dest_resources / "crates" / "hipparchia-sketch"
    if dest_crate.exists():
        shutil.rmtree(dest_crate)
    dest_crate.mkdir(parents=True, exist_ok=True)

    shutil.copy2(SKETCH_CRATE_SRC / "Cargo.toml", dest_crate / "Cargo.toml")
    shutil.copytree(SKETCH_CRATE_SRC / "src", dest_crate / "src")
    print(f"[bundled]   crates/hipparchia-sketch -> {dest_crate}")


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
    # When assembling into a macOS .app bundle (<out>/App.app/Contents/Resources),
    # keep the download cache alongside the bundle instead of inside Contents/.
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
        help="Destination resources directory; creates <dest>/toolchain and <dest>/crates/hipparchia-sketch",
    )
    parser.add_argument(
        "--manifest",
        type=Path,
        default=DEFAULT_MANIFEST,
        help=f"Path to toolchain-manifest.toml (default: {DEFAULT_MANIFEST})",
    )
    parser.add_argument(
        "--cache-dir",
        type=Path,
        default=None,
        help="Optional directory to cache downloaded .tar.xz archives",
    )
    parser.add_argument(
        "--skip-sketch-crate",
        action="store_true",
        help="Do not copy crates/hipparchia-sketch into <dest>/crates/hipparchia-sketch",
    )
    args = parser.parse_args()

    manifest = load_toml(args.manifest)
    rust_version = manifest["rust_version"]
    wasm_target = manifest["wasm_target"]
    hosts = manifest["hosts"]
    if args.host not in hosts:
        supported = ", ".join(sorted(hosts))
        raise SystemExit(f"Unsupported host triple '{args.host}'. Supported: {supported}")

    host_cfg = hosts[args.host]
    rust_std_cfg = manifest["rust_std"]

    cache_dir = args.cache_dir or default_cache_dir(args.dest)

    rustc_tar = download_and_verify(host_cfg["rustc_url"], host_cfg["rustc_sha256"], cache_dir)
    cargo_tar = download_and_verify(host_cfg["cargo_url"], host_cfg["cargo_sha256"], cache_dir)
    std_tar = download_and_verify(rust_std_cfg["url"], rust_std_cfg["sha256"], cache_dir)

    toolchain_dir = args.dest / "toolchain"
    if toolchain_dir.exists():
        shutil.rmtree(toolchain_dir)
    toolchain_dir.mkdir(parents=True, exist_ok=True)

    n_rustc = extract_component(
        rustc_tar,
        "rustc",
        toolchain_dir,
        lambda rel: keep_rustc_member(rel, args.host),
    )
    n_cargo = extract_component(
        cargo_tar,
        "cargo",
        toolchain_dir,
        keep_cargo_member,
    )
    n_std = extract_component(
        std_tar,
        f"rust-std-{wasm_target}",
        toolchain_dir,
        lambda rel: keep_rust_std_member(rel, wasm_target),
    )

    # Sanity-check expected entrypoints exist.
    exe_ext = ".exe" if "windows" in args.host else ""
    expected_files = [
        toolchain_dir / "bin" / f"cargo{exe_ext}",
        toolchain_dir / "bin" / f"rustc{exe_ext}",
        toolchain_dir / "lib" / "rustlib" / args.host / "bin" / f"rust-lld{exe_ext}",
    ]
    for expected in expected_files:
        if not expected.is_file():
            raise RuntimeError(f"Expected bundled toolchain binary missing: {expected}")

    std_lib_dir = toolchain_dir / "lib" / "rustlib" / wasm_target / "lib"
    rlibs = list(std_lib_dir.glob("*.rlib"))
    if not rlibs:
        raise RuntimeError(f"Expected wasm32 .rlib files missing in {std_lib_dir}")

    (toolchain_dir / "toolchain-info.txt").write_text(
        f"rust_version={rust_version}\nhost={args.host}\nwasm_target={wasm_target}\n",
        encoding="utf-8",
    )

    size_mib = dir_size_bytes(toolchain_dir) / 1024 / 1024
    print(
        f"[assembled] Rust {rust_version} ({args.host} -> {wasm_target}): "
        f"{n_rustc} rustc + {n_cargo} cargo + {n_std} std files, {size_mib:.2f} MiB uncompressed"
    )

    if not args.skip_sketch_crate:
        copy_sketch_crate(args.dest)

    return 0


if __name__ == "__main__":
    sys.exit(main())
