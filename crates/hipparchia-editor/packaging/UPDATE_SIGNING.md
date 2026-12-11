# Update Signing & Key Rotation

Hipparchia Editor verifies every automatic update using [minisign](https://jedisct1.github.io/minisign/) (Ed25519) signatures and SHA-256 checksums. Each signed release publishes:

- `latest.json` and `latest.json.minisig`
- Per-platform installer/archive files and matching `<asset>.minisig` signatures

The desktop editor embeds the public key in a single constant:
[`UPDATE_PUBLIC_KEY`](../src/updater.rs) in `crates/hipparchia-editor/src/updater.rs`.

If a release does not have a valid `latest.json` + `latest.json.minisig`, or if either the manifest or platform asset fails minisign or SHA-256 verification against the embedded public key, the editor refuses the update (there is no unsigned fallback).

## 1. Generate the Production Keypair (One-Time Setup)

Never commit a private key to the repository. Generate the signing keypair locally on a trusted machine:

### With `minisign` (recommended)

Current Homebrew and other `minisign` 2.x releases generate post-quantum SLH-DSA keys by default, which the in-app updater (`minisign_verify`, Ed25519 only) cannot verify. Always pass `-E` to generate an Ed25519 keypair (older `minisign` 0.11/0.12 generates Ed25519 by default and does not take `-E`):

```bash
# Install on macOS: brew install minisign
# Install on Ubuntu/Debian: sudo apt-get install minisign
minisign -G -E -p hipparchia-update.pub -s hipparchia-update.key
```

You will be prompted to enter a strong passphrase to encrypt `hipparchia-update.key` (recommended). Back up `hipparchia-update.key` and its passphrase in a password manager.

### Or with `rsign2`

```bash
# Install: cargo install rsign2
rsign generate -p hipparchia-update.pub -s hipparchia-update.key
```

Inspect the public key file:

```bash
cat hipparchia-update.pub
```

The second line is the base64 minisign public key string and starts with `RW`. If the second line does not start with `RW` (for example, an SLH-DSA key starting with `U0...`), it is the wrong kind of key and the updater will not be able to verify signatures made with it — regenerate the keypair with `-E`.

## 2. Store the Private Key in GitHub Actions Secrets

Upload the secret key file (and passphrase, if encrypted) to GitHub repository secrets:

```bash
gh secret set HIPPARCHIA_UPDATE_SIGNING_KEY -R timrodenbroeker/hipparchia < hipparchia-update.key
gh secret set HIPPARCHIA_UPDATE_SIGNING_PASSWORD -R timrodenbroeker/hipparchia
```

If you generated an unencrypted key (`minisign -G -E -W`), omit `HIPPARCHIA_UPDATE_SIGNING_PASSWORD`.

When `HIPPARCHIA_UPDATE_SIGNING_KEY` is absent, `.github/workflows/release.yml` still builds and uploads all platform installers cleanly, logs a warning, and skips `latest.json` and `.minisig` generation (so those releases are not installable by the in-app updater).

## 3. Embed the Public Key in the Editor

Copy the `RW...` line from `hipparchia-update.pub` into `UPDATE_PUBLIC_KEY` in `crates/hipparchia-editor/src/updater.rs`:

```rust
pub const UPDATE_PUBLIC_KEY: &str = "RW...";
```

Commit and merge that change before tagging the first signed release.

## 4. Rotating the Signing Key

Because already-installed copies of Hipparchia Editor verify updates strictly against the public key compiled into them:

1. **Planned rotation**:
   - Generate a new Ed25519 keypair (`minisign -G -E -p hipparchia-update-v2.pub -s hipparchia-update-v2.key`, checking that the second line of the `.pub` file starts with `RW`).
   - Update `UPDATE_PUBLIC_KEY` in `crates/hipparchia-editor/src/updater.rs` to the new public key and ship a transition release signed with the **old** `HIPPARCHIA_UPDATE_SIGNING_KEY` so existing installs can auto-update to the build carrying the new public key.
   - Once users have moved to the transition release, replace `HIPPARCHIA_UPDATE_SIGNING_KEY` (and `HIPPARCHIA_UPDATE_SIGNING_PASSWORD`) in GitHub Secrets with the **new** key for subsequent releases.
2. **Emergency rotation (compromised key)**:
   - Immediately replace `HIPPARCHIA_UPDATE_SIGNING_KEY` in GitHub Secrets and update `UPDATE_PUBLIC_KEY` in `crates/hipparchia-editor/src/updater.rs`.
   - Publish a new release and ask users to download it manually from GitHub Releases (installs pinned to the revoked key will refuse the new signature by design).
