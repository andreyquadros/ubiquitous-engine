# Builds the programs and the installer into takeo/dist; in the CI, also installs it, runs it and updates it.
#   packaging/windows/bundle.ps1 -Version 0.1.42
# Without a version it is a build for this computer, which never looks for another one.
param([string]$Version)
$ErrorActionPreference = "Stop"
Set-Location "$PSScriptRoot/../.."

$env:TAKEO_VERSION = $Version
$env:TAKEO_COMMIT = git rev-parse --short=7 HEAD
$env:TAKEO_DATE = git log -1 "--format=%cs"
if (-not $Version) { $Version = "0.1.0" }
cargo build --release --locked -p takeo-app -p takeo-cli
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$bin = (Resolve-Path "$target/release").Path
# Next to the programs, as they will be when installed.
New-Item "$bin/scenery" -ItemType Directory -Force | Out-Null
Copy-Item assets/scenery/*.webp "$bin/scenery"

& "$bin/takeo.exe" doctor
if ($LASTEXITCODE) { throw "takeo doctor: $LASTEXITCODE" }
# A program of the graphical subsystem does not block PowerShell: wait for it explicitly.
$p = Start-Process "$bin/takeo-app.exe" -ArgumentList "--self-test" -PassThru -Wait
if ($p.ExitCode) { throw "Takeo --self-test: $($p.ExitCode)" }

$nsis = (Get-Command makensis -ErrorAction SilentlyContinue).Source
if (-not $nsis) { $nsis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe" }
if (-not (Test-Path $nsis)) {
  choco install nsis -y --no-progress
  if ($LASTEXITCODE) { throw "NSIS" }
}
Remove-Item dist -Recurse -Force -ErrorAction SilentlyContinue
New-Item dist -ItemType Directory | Out-Null
$out = "$((Resolve-Path dist).Path)\Takeo-$Version-windows-x64-setup.exe"
& $nsis /V2 /DVERSION=$Version "/DBIN=$bin" "/DOUT=$out" packaging/windows/takeo.nsi
if ($LASTEXITCODE) { throw "makensis: $LASTEXITCODE" }

if ($env:CI) {
  $dir = "$env:RUNNER_TEMP\takeo-install"
  Start-Process $out -ArgumentList "/S", "/D=$dir" -Wait
  $p = Start-Process "$dir\Takeo.exe" -ArgumentList "--self-test" -PassThru -Wait
  if ($p.ExitCode) { throw "installed Takeo --self-test: $($p.ExitCode)" }
  $said = & "$dir\cli\takeo.exe" doctor
  if ($LASTEXITCODE -or -not ($said -match "^ok .*Paisagens")) { $said; throw "installed takeo doctor" }
  $shown = (Get-Item "$dir\Takeo.exe").VersionInfo.ProductVersion
  if ($shown -ne $Version) { throw "Takeo.exe says it is version '$shown'" }
  # The signature is of a key of the test: the program under test runs the installer that the test has checked.
  # With `--workspace` it is the test that the workflow has already compiled.
  $env:TAKEO_PACKAGED = $out
  cargo test --locked --workspace --test change
  if ($LASTEXITCODE) { throw "update of the installed Takeo: $LASTEXITCODE" }
}
Write-Output $out
