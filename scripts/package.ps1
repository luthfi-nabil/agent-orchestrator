<#
.SYNOPSIS
  Builds the portable Windows folder and Inno Setup installer of Agent Monitor.

.DESCRIPTION
  Checks `cargo fmt` and `cargo clippy`, builds the release binaries, assembles
  `dist\AgentMonitor-<version>-win-x64\` (agent-monitor.exe, am-helper.exe, LICENSE.txt, README.txt,
  VERSION.txt, THIRD-PARTY.txt, docs\), zips it, builds the Windows installer
  `dist\AgentMonitor-<version>-win-x64-setup.exe` (via Inno Setup 6 `ISCC.exe`), writes
  SHA-256 checksums and lists the DLLs each program needs. It never commits, tags or pushes.

  Usage (from the `app` folder):   powershell -File scripts\package.ps1
  Skip the checks while iterating: powershell -File scripts\package.ps1 -SkipChecks
  Skip building the installer:     powershell -File scripts\package.ps1 -SkipInstaller
  A private build folder:          $env:CARGO_TARGET_DIR = 'target-pkg'
  Build without the speech engine: powershell -File scripts\package.ps1 -NoSpeech

  The release build has the Whisper speech engine on the graphics card (`--features vulkan`):
  meeting transcripts, Realtime and voice input need it. It needs CMake, LLVM and the Vulkan SDK
  (docs\run.md, "Media crate"); the script stops when one is missing.
#>
param(
    [switch]$SkipChecks,
    [switch]$SkipInstaller,
    [switch]$NoSpeech
)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)   # the app folder
$app = (Get-Location).Path

# Ensure MSYS2 MinGW64 is first in PATH when present (needed by cc-rs / ring on Windows GNU toolchain).
if ((Test-Path 'C:\msys64\mingw64\bin') -and -not ($env:PATH -like 'C:\msys64\mingw64\bin;*')) {
    $env:PATH = "C:\msys64\mingw64\bin;$env:PATH"
}

function Step($text) { Write-Host "== $text" -ForegroundColor Cyan }
function Run($exe, [string[]]$arguments) {
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) { throw "$exe $($arguments -join ' ') failed with exit code $LASTEXITCODE" }
}

# --- version, commit, date ---------------------------------------------------------------
$cargoToml = Get-Content (Join-Path $app 'Cargo.toml') -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'no version in Cargo.toml' }
$version = $Matches[1]
$commit = (git rev-parse --short HEAD 2>$null); if (-not $commit) { $commit = 'unknown' }
$date = (git log -1 --format=%cs 2>$null); if (-not $date) { $date = 'unknown' }
$rustc = (rustc --version)
$name = "AgentMonitor-$version-win-x64"
Write-Host "Agent Monitor $version ($commit, $date) -> $name"

# --- checks ------------------------------------------------------------------------------
if (-not $SkipChecks) {
    Step 'cargo fmt --check'
    Run 'cargo' @('fmt', '--all', '--', '--check')
    Step 'cargo clippy -D warnings'
    Run 'cargo' @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
}

# --- build -------------------------------------------------------------------------------
$targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
if ($NoSpeech) {
    Step 'cargo build --release (no speech engine)'
    Run 'cargo' @('build', '--release', '-p', 'am-app', '-p', 'am-helper')
}
else {
    # The recipe of docs\run.md "Media crate": CMake, libclang and the Vulkan SDK.
    if (-not $env:VULKAN_SDK -or -not (Test-Path $env:VULKAN_SDK)) {
        $sdk = Get-ChildItem 'C:\VulkanSDK' -Directory -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -Last 1
        if (-not $sdk) { throw 'the speech engine needs the Vulkan SDK (or pass -NoSpeech)' }
        $env:VULKAN_SDK = $sdk.FullName
    }
    if (-not $env:LIBCLANG_PATH) { $env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin' }
    if (-not (Test-Path (Join-Path $env:LIBCLANG_PATH 'libclang.dll'))) { throw 'the speech engine needs LLVM (libclang.dll; or pass -NoSpeech)' }
    if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) {
        if (-not (Test-Path 'C:\Program Files\CMake\bin\cmake.exe')) { throw 'the speech engine needs CMake (or pass -NoSpeech)' }
        $env:PATH = "$env:PATH;C:\Program Files\CMake\bin"
    }
    if (-not $env:BINDGEN_EXTRA_CLANG_ARGS -and (rustc -vV | Select-String 'host: .*windows-gnu')) {
        $clangInc = Get-ChildItem 'C:\Program Files\LLVM\lib\clang' -Directory | Sort-Object { [int]($_.Name -split '\.')[0] } | Select-Object -Last 1
        $env:BINDGEN_EXTRA_CLANG_ARGS = "--target=x86_64-w64-windows-gnu -isystem C:/PROGRA~1/LLVM/lib/clang/$($clangInc.Name)/include -isystem C:/msys64/mingw64/include"
    }
    # CMake stops at object paths over 250 characters, so the build folder gets a short drive name
    # for the time of the build. One job: several C++ jobs at once ran out of memory before.
    New-Item -ItemType Directory -Force -Path $targetRoot | Out-Null
    $fullTarget = (Resolve-Path $targetRoot).ProviderPath
    $letter = 'T', 'S', 'R', 'Q', 'P' | Where-Object { -not (Test-Path "${_}:\") -and -not (Get-PSDrive $_ -ErrorAction SilentlyContinue) } | Select-Object -First 1
    if (-not $letter) { throw 'no free drive letter for the short build path' }
    $oldTarget = $env:CARGO_TARGET_DIR
    Step "cargo build --release --features vulkan (${letter}: = $fullTarget)"
    Run 'subst' @("${letter}:", $fullTarget)
    try {
        $env:CARGO_TARGET_DIR = "${letter}:\"
        Run 'cargo' @('build', '--release', '-j', '1', '-p', 'am-app', '-p', 'am-helper', '--features', 'am-app/vulkan')
    }
    finally {
        $env:CARGO_TARGET_DIR = $oldTarget
        & subst "${letter}:" /D
    }
}
$rel = Join-Path $targetRoot 'release'
foreach ($f in 'agent-monitor.exe', 'am-helper.exe') {
    if (-not (Test-Path (Join-Path $rel $f))) { throw "missing build output $f in $rel" }
}

# --- folder ------------------------------------------------------------------------------
Step "assemble dist\$name"
$dist = Join-Path $app 'dist'
$out = Join-Path $dist $name
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force -Path $out | Out-Null
Copy-Item (Join-Path $rel 'agent-monitor.exe') $out
Copy-Item (Join-Path $rel 'am-helper.exe') $out
Copy-Item (Join-Path $app 'LICENSE') (Join-Path $out 'LICENSE.txt')

@"
Agent Monitor $version

1. Unzip this folder anywhere (a path with spaces is fine, so is another drive).
2. Start agent-monitor.exe. There is no installer, no service and no registry entry.
   Windows SmartScreen may warn on the first start because the program is not signed:
   choose "More info", then "Run anyway".
   Meeting transcripts and Realtime need a graphics driver with Vulkan (current NVIDIA, AMD and
   Intel drivers have it) and the speech model (Settings > Recording and speech > Download).
3. Keep am-helper.exe next to agent-monitor.exe: agents call it to report what they do.
4. Agents use your own subscription CLIs (Claude Code, Antigravity, ...). No API key is needed.

Where your data lives (nothing is stored in this folder):
  - each project folder:   <project>\.agentmonitor\
  - the app's own state:   %APPDATA%\AgentMonitor\   (settings, tabs, logs\)
  - saved secrets:         Windows Credential Manager (entries named AgentMonitor)

Update: unzip the new folder and delete this one. Your data stays.
Remove completely: delete this folder, then the three places above if you want them gone.
The guide is in the docs\ folder (start with getting-started.md).
License: MIT (see LICENSE.txt). Third-party crate licenses: THIRD-PARTY.txt.
"@ | Set-Content -Encoding UTF8 (Join-Path $out 'README.txt')

@"
Agent Monitor
version:    $version
commit:     $commit
build date: $date
compiler:   $rustc
speech:     $(if ($NoSpeech) { 'none' } else { 'whisper.cpp (Vulkan)' })
"@ | Set-Content -Encoding UTF8 (Join-Path $out 'VERSION.txt')

# Licences of the crates in the build (name, version, licence), from cargo metadata.
Step 'THIRD-PARTY.txt'
$meta = cargo metadata --format-version 1 --locked | ConvertFrom-Json
$lines = $meta.packages | Where-Object { $_.source } | Sort-Object name, version |
    ForEach-Object { '{0} {1}: {2}' -f $_.name, $_.version, $(if ($_.license) { $_.license } else { 'see the crate' }) }
if (-not $NoSpeech) { $lines = @($lines) + 'whisper.cpp and ggml (built by whisper-rs-sys): MIT' }
("Crates used by Agent Monitor $version`r`n" + ($lines -join "`r`n")) | Set-Content -Encoding UTF8 (Join-Path $out 'THIRD-PARTY.txt')

$userDocs = Join-Path $app 'docs\user'
if (Test-Path $userDocs) { Copy-Item $userDocs (Join-Path $out 'docs') -Recurse }
else { New-Item -ItemType Directory -Force -Path (Join-Path $out 'docs') | Out-Null }

# Record the shipped documentation for safe obsolete-file cleanup during updates.
$docsRoot = Join-Path $out 'docs'
$manifest = @(Get-ChildItem -LiteralPath $docsRoot -File -Recurse | Sort-Object FullName | ForEach-Object {
    $relative = $_.FullName.Substring($docsRoot.Length + 1)
    '{0} {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash, $relative
})
[IO.File]::WriteAllLines((Join-Path $out 'docs-manifest.txt'), [string[]]$manifest, [Text.UTF8Encoding]::new($true))

# --- zip and checksum --------------------------------------------------------------------
Step 'zip and SHA-256'
$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $out -DestinationPath $zip -CompressionLevel Optimal
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content -Encoding ASCII "$zip.sha256"

# --- Windows installer (Inno Setup 6) ----------------------------------------------------
$setupExe = $null
$setupHash = $null
if (-not $SkipInstaller) {
    $iss = Join-Path $app 'installer\agent-monitor.iss'
    $iscc = (Get-Command 'iscc' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1)
    if (-not $iscc) {
        foreach ($candidate in @(
            (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
            'C:\Program Files (x86)\Inno Setup 6\ISCC.exe',
            'C:\Program Files\Inno Setup 6\ISCC.exe'
        )) {
            if (Test-Path $candidate) { $iscc = $candidate; break }
        }
    }
    if (-not $iscc) {
        Write-Warning "Inno Setup 6 (ISCC.exe) not found; skipping installer. Install via: winget install JRSoftware.InnoSetup"
    }
    elseif (-not (Test-Path $iss)) {
        throw "missing installer script $iss"
    }
    else {
        Step 'build Windows installer (Inno Setup 6)'
        $setupName = "$name-setup.exe"
        $setupExe = Join-Path $dist $setupName
        if (Test-Path $setupExe) { Remove-Item $setupExe -Force }
        Run $iscc @(
            "/DAppVersion=$version",
            "/DStageDir=$out",
            "/DOutputDir=$dist",
            $iss
        )
        if (-not (Test-Path $setupExe)) { throw "installer output missing: $setupExe" }
        $setupHash = (Get-FileHash $setupExe -Algorithm SHA256).Hash.ToLower()
        "$setupHash  $setupName" | Set-Content -Encoding ASCII "$setupExe.sha256"
    }
}

# --- what the programs need --------------------------------------------------------------
Step 'DLLs each program needs'
$dump = $null
foreach ($tool in 'dumpbin', 'objdump') { if (Get-Command $tool -ErrorAction SilentlyContinue) { $dump = $tool; break } }
foreach ($f in 'agent-monitor.exe', 'am-helper.exe') {
    $p = Join-Path $out $f
    if ($dump -eq 'dumpbin') {
        $txt = & dumpbin /dependents $p
        $dll = $txt | Select-String -Pattern '^\s+(\S+\.dll)\s*$' | ForEach-Object { $_.Matches[0].Groups[1].Value }
    }
    elseif ($dump -eq 'objdump') {
        $txt = & objdump -p $p
        $dll = $txt | Select-String -Pattern 'DLL Name:\s*(\S+)' | ForEach-Object { $_.Matches[0].Groups[1].Value }
    }
    else { $dll = @('(no dumpbin or objdump on this PC)') }
    Write-Host ("{0}: {1}" -f $f, (($dll | Sort-Object -Unique) -join ', '))
}

Step 'result'
Get-ChildItem $out | ForEach-Object { '{0,-22} {1,12:N0} bytes' -f $_.Name, $_.Length } | Write-Host
Write-Host ("{0}  {1:N0} bytes" -f $zip, (Get-Item $zip).Length)
Write-Host "sha256 $hash"
if ($setupExe -and (Test-Path $setupExe)) {
    Write-Host ("{0}  {1:N0} bytes" -f $setupExe, (Get-Item $setupExe).Length)
    Write-Host "sha256 $setupHash"
}
Write-Host 'Done. Nothing was committed or tagged.'
