#!/usr/bin/env python3
"""Generate and minisign `latest.json` plus per-platform `.minisig` signatures
for Hipparchia Editor desktop releases.

Environment variables:
  HIPPARCHIA_UPDATE_SIGNING_KEY      Raw or base64-encoded minisign secret key
                                     file contents. When unset/empty, signing is
                                     skipped with a clear warning so platform
                                     installers still ship without an updater
                                     manifest.
  HIPPARCHIA_UPDATE_SIGNING_PASSWORD Optional passphrase protecting the secret
                                     key (omit or leave empty for an unencrypted
                                     key created with `minisign -G -W`).
"""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

PLATFORM_SPECS: list[tuple[str, str, str]] = [
    ("-macos-arm64.dmg", "darwin-aarch64", "macos-dmg"),
    ("-macos-x86_64.dmg", "darwin-x86_64", "macos-dmg"),
    ("-windows-x86_64-setup.exe", "windows-x86_64", "windows-installer"),
    ("-windows-x86_64-portable.zip", "windows-x86_64-portable", "windows-portable-zip"),
    ("-linux-x86_64.tar.xz", "linux-x86_64", "linux-tar-xz"),
]


def emit_warning(msg: str) -> None:
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::warning::{msg}", flush=True)
    print(f"[update-sign] WARNING: {msg}", file=sys.stderr, flush=True)


def append_summary(markdown: str) -> None:
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    with open(summary_path, "a", encoding="utf-8") as fh:
        fh.write(markdown)
        if not markdown.endswith("\n"):
            fh.write("\n")


def decode_signing_key(raw_env: str) -> str:
    """Accept either raw multiline minisign secret key text or base64-encoded key text."""
    text = raw_env.strip()
    if text.startswith("untrusted comment:") and "\n" in text:
        return text + "\n"
    try:
        decoded = base64.b64decode(text, validate=True).decode("utf-8").strip()
        if decoded.startswith("untrusted comment:"):
            return decoded + "\n"
    except Exception:
        pass
    # Fall back to raw text as-is (e.g. single-line or custom comment).
    return text + "\n"


def compute_sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        while chunk := fh.read(256 * 1024):
            h.update(chunk)
    return h.hexdigest()


def find_signer_tool() -> tuple[str, str]:
    minisign = shutil.which("minisign")
    if minisign:
        return ("minisign", minisign)
    rsign = shutil.which("rsign")
    if rsign:
        return ("rsign", rsign)
    raise RuntimeError(
        "Neither 'minisign' nor 'rsign' was found on PATH. "
        "Install minisign (e.g. `apt-get install -y minisign`) before running this script."
    )


def sign_file(
    tool_kind: str,
    tool_bin: str,
    key_path: Path,
    password: str,
    target_file: Path,
    sig_out: Path,
    trusted_comment: str,
) -> str:
    if tool_kind == "minisign":
        cmd = [
            tool_bin,
            "-S",
            "-H",
            "-s",
            str(key_path),
            "-m",
            str(target_file),
            "-x",
            str(sig_out),
            "-t",
            trusted_comment,
        ]
        res = subprocess.run(
            cmd,
            input=(password + "\n").encode("utf-8"),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    else:
        cmd = [
            tool_bin,
            "sign",
            str(target_file),
            "-s",
            str(key_path),
            "-x",
            str(sig_out),
            "-t",
            trusted_comment,
        ]
        if not password:
            cmd.append("-W")
        res = subprocess.run(
            cmd,
            input=(password + "\n").encode("utf-8") if password else None,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )

    if res.returncode != 0:
        stderr = res.stderr.decode("utf-8", errors="replace").strip()
        stdout = res.stdout.decode("utf-8", errors="replace").strip()
        raise RuntimeError(
            f"{tool_kind} signing failed for {target_file.name} (exit {res.returncode}): {stderr or stdout}"
        )

    return sig_out.read_text(encoding="utf-8").strip()


def check_embedded_pubkey_warning(updater_rs: Path | None) -> None:
    if not updater_rs or not updater_rs.is_file():
        return
    src = updater_rs.read_text(encoding="utf-8")
    m = re.search(r'pub const UPDATE_PUBLIC_KEY:\s*&str\s*=\s*"([^"]*)";', src)
    if not m:
        return
    val = m.group(1).strip()
    if not val or val == "REPLACE_WITH_PRODUCTION_MINISIGN_PUBLIC_KEY":
        emit_warning(
            f"{updater_rs} still has placeholder UPDATE_PUBLIC_KEY. "
            "Desktop builds will refuse signed updates until the production minisign public key is committed."
        )


def match_platform(filename: str) -> tuple[str, str] | None:
    if filename.endswith(".minisig") or filename in ("latest.json", "SHA256SUMS.txt"):
        return None
    for suffix, platform_key, kind in PLATFORM_SPECS:
        if filename.endswith(suffix):
            return (platform_key, kind)
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", type=Path, required=True, help="Directory with release assets")
    parser.add_argument("--version", required=True, help="Semver release version (without leading v)")
    parser.add_argument("--tag", required=True, help="Git release tag (e.g. v0.2.0)")
    parser.add_argument("--repo", default="timrodenbroeker/hipparchia", help="GitHub owner/repo")
    parser.add_argument("--notes", default="", help="Release notes text to embed in latest.json")
    parser.add_argument(
        "--updater-rs",
        type=Path,
        default=Path("crates/hipparchia-editor/src/updater.rs"),
        help="Path to updater.rs to check for placeholder UPDATE_PUBLIC_KEY",
    )
    args = parser.parse_args()

    key_env = os.environ.get("HIPPARCHIA_UPDATE_SIGNING_KEY", "").strip()
    password = os.environ.get("HIPPARCHIA_UPDATE_SIGNING_PASSWORD", "")

    if not key_env:
        emit_warning(
            "HIPPARCHIA_UPDATE_SIGNING_KEY secret is not configured; skipping latest.json and minisign signatures. "
            "Platform installers will still be uploaded, but this release will not be installable via the in-app updater."
        )
        append_summary(
            "\n> **Update signing skipped**: `HIPPARCHIA_UPDATE_SIGNING_KEY` secret is not configured. "
            "Installers were packaged normally, but `latest.json` and `.minisig` signatures were omitted, "
            "so this release is not installable by the in-app updater.\n"
        )
        return 0

    check_embedded_pubkey_warning(args.updater_rs)

    assets_dir: Path = args.assets_dir
    if not assets_dir.is_dir():
        raise SystemExit(f"Assets directory not found: {assets_dir}")

    tool_kind, tool_bin = find_signer_tool()
    clean_version = args.version.lstrip("vV")
    base_dl = f"https://github.com/{args.repo}/releases/download/{args.tag}"
    release_url = f"https://github.com/{args.repo}/releases/tag/{args.tag}"
    pub_date = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    key_text = decode_signing_key(key_env)
    with tempfile.TemporaryDirectory(prefix="hipparchia-sign-") as tmp:
        key_path = Path(tmp) / "minisign.key"
        key_path.write_text(key_text, encoding="utf-8")
        os.chmod(key_path, stat.S_IRUSR | stat.S_IWUSR)

        platforms: dict[str, dict[str, object]] = {}
        for entry in sorted(assets_dir.iterdir()):
            if not entry.is_file():
                continue
            matched = match_platform(entry.name)
            if not matched:
                continue
            platform_key, kind = matched
            sig_path = assets_dir / f"{entry.name}.minisig"
            trusted = f"hipparchia-editor {args.tag} {platform_key} {entry.name}"
            sig_text = sign_file(
                tool_kind, tool_bin, key_path, password, entry, sig_path, trusted
            )
            platforms[platform_key] = {
                "url": f"{base_dl}/{entry.name}",
                "filename": entry.name,
                "kind": kind,
                "size": entry.stat().st_size,
                "sha256": compute_sha256(entry),
                "signature": sig_text,
            }
            print(f"[update-sign] signed {entry.name} ({platform_key})")

        if not platforms:
            raise SystemExit(f"No recognized platform release assets found in {assets_dir}")

        manifest = {
            "version": clean_version,
            "tag": args.tag,
            "pub_date": pub_date,
            "notes": args.notes,
            "release_url": release_url,
            "platforms": platforms,
        }
        manifest_path = assets_dir / "latest.json"
        manifest_path.write_text(
            json.dumps(manifest, indent=2, sort_keys=False) + "\n",
            encoding="utf-8",
        )
        manifest_sig_path = assets_dir / "latest.json.minisig"
        sign_file(
            tool_kind,
            tool_bin,
            key_path,
            password,
            manifest_path,
            manifest_sig_path,
            f"hipparchia-editor {args.tag} latest.json",
        )
        print(f"[update-sign] generated and signed {manifest_path.name} ({len(platforms)} platforms)")

    append_summary(
        f"\n### Signed Auto-Update Manifest\n"
        f"- Generated `latest.json` + `latest.json.minisig` and `.minisig` signatures for {len(platforms)} platform asset(s).\n"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
