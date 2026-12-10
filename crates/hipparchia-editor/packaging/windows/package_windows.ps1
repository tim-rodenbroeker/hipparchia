#Requires -Version 5.1
<#
.SYNOPSIS
    Package Hipparchia Editor for Windows x86_64 as:
      1. A per-user Inno Setup installer (Hipparchia-Editor-<version>-windows-x86_64-setup.exe)
      2. A self-contained portable .zip (Hipparchia-Editor-<version>-windows-x86_64-portable.zip)
    Both bundle the pinned minimal Rust wasm32 toolchain, crates/hipparchia-sketch, and llama-server.
#>
param(
    [string]$Version = "",
    [string]$BinPath = "",
    [string]$OutDir = "",
    [string]$CacheDir = "",
    [switch]$SkipVerify,
    [switch]$SkipInstaller
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$PackagingDir = Split-Path -Parent $ScriptDir
$RepoRoot = (Resolve-Path (Join-Path $PackagingDir "..\..\..")).Path
$HostTriple = "x86_64-pc-windows-msvc"

if (-not $Version) {
    $Version = python -c "import tomllib, pathlib; print(tomllib.loads(pathlib.Path(r'$RepoRoot\crates\hipparchia-editor\Cargo.toml').read_text())['package']['version'])"
    if ($LASTEXITCODE -ne 0) { throw "Failed to read version from Cargo.toml" }
    $Version = $Version.Trim()
}

if (-not $OutDir) {
    $OutDir = Join-Path $RepoRoot "target\dist\windows-x86_64"
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

if (-not $BinPath) {
    Write-Host "[build] cargo build --release -p hipparchia-editor --target $HostTriple"
    cargo build --manifest-path (Join-Path $RepoRoot "Cargo.toml") --release -p hipparchia-editor --target $HostTriple
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $BinPath = Join-Path $RepoRoot "target\$HostTriple\release\hipparchia-editor.exe"
}

if (-not (Test-Path $BinPath)) {
    throw "Editor binary not found at $BinPath"
}

$FolderName = "Hipparchia-Editor-$Version-windows-x86_64"
$StageDir = Join-Path $OutDir $FolderName
$ZipName = "$FolderName-portable.zip"
$ZipPath = Join-Path $OutDir $ZipName
$SetupName = "$FolderName-setup.exe"
$SetupPath = Join-Path $OutDir $SetupName
$IconPath = Join-Path $OutDir "hipparchia-editor.ico"

if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item -Force $BinPath (Join-Path $StageDir "hipparchia-editor.exe")

# Fetch, verify, and assemble minimal Windows Rust toolchain + crates/hipparchia-sketch
$FetchArgs = @(
    (Join-Path $PackagingDir "fetch_toolchain.py"),
    "--host", $HostTriple,
    "--dest", $StageDir
)
if ($CacheDir) {
    $FetchArgs += @("--cache-dir", $CacheDir)
}
python @FetchArgs
if ($LASTEXITCODE -ne 0) { throw "fetch_toolchain.py failed" }

# Fetch, verify, and assemble bundled llama-server + runtime DLLs + MIT LICENSE
$LlamaArgs = @(
    (Join-Path $PackagingDir "fetch_llama.py"),
    "--host", $HostTriple,
    "--dest", $StageDir
)
if ($CacheDir) {
    $LlamaArgs += @("--cache-dir", $CacheDir)
}
python @LlamaArgs
if ($LASTEXITCODE -ne 0) { throw "fetch_llama.py failed" }

@"
Hipparchia Editor $Version (Windows x86_64)

Run hipparchia-editor.exe to launch the editor.
This folder includes a self-contained Rust toolchain (rustc, cargo, and the
wasm32-unknown-unknown standard library) plus hipparchia-sketch, and a bundled
llama.cpp server (llama\llama-server.exe, MIT license in llama\LICENSE) for the
optional local AI Coach, so no separate Rust, Visual Studio, or Ollama
installation is required.

Keep the 'toolchain', 'crates', and 'llama' directories alongside hipparchia-editor.exe.
"@ | Set-Content -Encoding UTF8 (Join-Path $StageDir "README.txt")

# Verify the packaged executable compiles and runs a sketch with PATH stripped of cargo/rustc
if (-not $SkipVerify) {
    Write-Host "[verify] running packaged exe with stripped PATH (System32 only) and isolated profile..."
    $ExePath = Join-Path $StageDir "hipparchia-editor.exe"
    python -c @'
import os, subprocess, sys, tempfile
exe = sys.argv[1]
sysroot = os.environ.get("SystemRoot", r"C:\Windows")
with tempfile.TemporaryDirectory(prefix="hipparchia-win-verify-") as tmp:
    env = {
        "SystemRoot": sysroot,
        "SystemDrive": os.environ.get("SystemDrive", "C:"),
        "WINDIR": sysroot,
        "COMSPEC": os.path.join(sysroot, "System32", "cmd.exe"),
        "PROCESSOR_ARCHITECTURE": os.environ.get("PROCESSOR_ARCHITECTURE", "AMD64"),
        "PATH": os.path.join(sysroot, "System32") + ";" + sysroot,
        "USERPROFILE": tmp,
        "HOME": tmp,
        "LOCALAPPDATA": os.path.join(tmp, "LocalAppData"),
        "APPDATA": os.path.join(tmp, "AppData"),
        "TEMP": os.path.join(tmp, "Temp"),
        "TMP": os.path.join(tmp, "Temp"),
    }
    for k in ("LOCALAPPDATA", "APPDATA", "TEMP"):
        os.makedirs(env[k], exist_ok=True)
    res = subprocess.run([exe, "--verify-sketch", "--require-bundled"], env=env)
    sys.exit(res.returncode)
'@ $ExePath
    if ($LASTEXITCODE -ne 0) { throw "Packaged Windows verification failed" }
}

Write-Host "[zip] creating $ZipPath..."
if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
python -c @'
import os, sys, zipfile
stage, zip_path, root_name = sys.argv[1], sys.argv[2], sys.argv[3]
with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
    for root, _, files in os.walk(stage):
        for fn in sorted(files):
            full = os.path.join(root, fn)
            rel = os.path.relpath(full, stage)
            zf.write(full, os.path.join(root_name, rel))
'@ $StageDir $ZipPath $FolderName
if ($LASTEXITCODE -ne 0) { throw "Zip creation failed" }

$ZipSizeMiB = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
$LlamaRawBytes = (Get-Content (Join-Path $StageDir "llama\llama-info.txt") | Where-Object { $_ -like "raw_bytes=*" } | Select-Object -First 1) -replace "^raw_bytes=", ""
$LlamaRawMiB = [math]::Round(([double]$LlamaRawBytes) / 1MB, 2)

# Generate multi-resolution Windows .ico for the installer and Start Menu / Desktop shortcuts
python (Join-Path $PackagingDir "make_icon.py") --ico $IconPath
if ($LASTEXITCODE -ne 0) { throw "make_icon.py --ico failed" }

$SetupSizeMiB = $null
if (-not $SkipInstaller) {
    $IsccCmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    $IsccPath = if ($IsccCmd) { $IsccCmd.Source } else { $null }
    if (-not $IsccPath) {
        foreach ($candidate in @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
            "${env:LOCALAPPDATA}\Programs\Inno Setup 6\ISCC.exe"
        )) {
            if ($candidate -and (Test-Path $candidate)) {
                $IsccPath = $candidate
                break
            }
        }
    }
    if (-not $IsccPath) {
        throw "Inno Setup 6 (ISCC.exe) not found. Install Inno Setup 6 or pass -SkipInstaller to build only the portable zip."
    }

    $IssFile = Join-Path $ScriptDir "hipparchia-editor.iss"
    Write-Host "[inno] building per-user installer $SetupPath..."
    $IsccArgs = @(
        "/Q",
        "/DAppVersion=$Version",
        "/DStageDir=$StageDir",
        "/DOutDir=$OutDir",
        "/DIconFile=$IconPath"
    )
    # Optional Authenticode signing hook (see packaging/README.md):
    # If WINDOWS_SIGNTOOL_CMD is set (e.g. from CI secrets), enable Inno Setup SignTool.
    if ($env:WINDOWS_SIGNTOOL_CMD) {
        $IsccArgs += "/Ssigntool=$($env:WINDOWS_SIGNTOOL_CMD)"
        $IsccArgs += "/DEnableSignTool=1"
    }
    $IsccArgs += $IssFile

    & $IsccPath @IsccArgs
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup compilation failed" }
    if (-not (Test-Path $SetupPath)) { throw "Expected installer not found at $SetupPath" }
    $SetupSizeMiB = [math]::Round((Get-Item $SetupPath).Length / 1MB, 2)
    Write-Host "[done] $SetupPath ($SetupSizeMiB MiB, per-user Inno Setup installer)"
}

Write-Host "[done] $ZipPath ($ZipSizeMiB MiB, portable zip, bundled llama-server $LlamaRawMiB MiB raw)"

if ($env:GITHUB_STEP_SUMMARY) {
    $SignNote = if ($env:WINDOWS_SIGNTOOL_CMD) { "Authenticode signed" } else { "unsigned (SmartScreen will warn until a code-signing certificate is configured)" }
    @"
### Windows (x86_64) Package Summary
- Installer: ``$SetupName`` ($SetupSizeMiB MiB) — $SignNote
- Portable ZIP: ``$ZipName`` ($ZipSizeMiB MiB)
- Bundled ``llama-server.exe``: $LlamaRawMiB MiB uncompressed
"@ | Add-Content -Encoding UTF8 $env:GITHUB_STEP_SUMMARY
}
