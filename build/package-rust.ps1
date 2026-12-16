<#
  Packages the Rust build of Open Note (3.0.0 and later): no runtime to ship, just two exes.
    publish\OpenNote-<ver>-win-x64.zip       portable: unzip and run OpenNote.exe
    publish\OpenNote-<ver>-x64.msix          for the Microsoft Store (unsigned: the Store signs it)
    publish\OpenNote-Setup-<ver>-x64.exe     installer for GitHub Releases (Inno Setup)
  Uses the same Store identity, manifest and installer script as the C# releases, so a Store update keeps the
  same product and the same data. Tools: makeappx.exe (Windows SDK or the Microsoft.Windows.SDK.BuildTools NuGet
  package) and ISCC.exe (Inno Setup 6 or 7); pass -MakeAppx / -Iscc if they are not in the usual places.
#>
param(
    [string]$Version,
    [string]$MakeAppx,
    [string]$Iscc,
    [string]$IdentityName = "Lovebasicsagain.OpenNoteStickyNotes",
    [string]$Publisher = "CN=C3B8BC78-4DA3-401C-ABD2-A8AD58E13D75",
    [string]$PublisherDisplayName = "Love basics again",
    [string]$DisplayName = "Open Note Sticky Notes",
    [switch]$SkipBuild
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$rust = Join-Path $root "rust"
$out = Join-Path $root "publish"
$app = Join-Path $out "OpenNote"
$release = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR "release" } else { Join-Path $rust "target\release" }

if (-not $Version) { $Version = ([regex]::Match((Get-Content (Join-Path $rust "Cargo.toml") -Raw), '(?m)^version\s*=\s*"([^"]+)"')).Groups[1].Value }
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must look like 1.2.3 (got '$Version')." }

function Invoke-Native([string]$exe) { & $exe @args; if ($LASTEXITCODE -ne 0) { throw "$exe failed with exit code $LASTEXITCODE." } }

if (-not $SkipBuild) {
    Write-Host "== Build $Version (release)"
    Push-Location $rust; try { Invoke-Native cargo build --offline --release } finally { Pop-Location }
}
if (Test-Path $app) { Remove-Item $app -Recurse -Force }
New-Item -ItemType Directory $app -Force | Out-Null
foreach ($f in "OpenNote.exe", "opennote-ai.exe") { Copy-Item (Join-Path $release $f) $app }
New-Item -ItemType Directory $out -Force | Out-Null

Write-Host "== Zip"
$zip = Join-Path $out "OpenNote-$Version-win-x64.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path (Join-Path $app "*") -DestinationPath $zip

Write-Host "== MSIX"
if (-not $MakeAppx) {
    $MakeAppx = @(Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName)[0]
}
if (-not $MakeAppx) { Write-Warning "makeappx.exe not found: skipping the MSIX." } else {
    $stage = Join-Path $out "msix-stage"
    if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
    Copy-Item $app $stage -Recurse
    Copy-Item (Join-Path $root "packaging\msix\Images") (Join-Path $stage "Images") -Recurse
    $manifest = (Get-Content (Join-Path $root "packaging\msix\AppxManifest.xml") -Raw).
        Replace('$(IdentityName)', $IdentityName).
        Replace('$(DisplayName)', [System.Security.SecurityElement]::Escape($DisplayName)).
        Replace('$(Publisher)', [System.Security.SecurityElement]::Escape($Publisher)).
        Replace('$(PublisherDisplayName)', [System.Security.SecurityElement]::Escape($PublisherDisplayName)).
        Replace('$(Version)', "$Version.0")  # the Store needs the 4th part to be 0
    [System.IO.File]::WriteAllText((Join-Path $stage "AppxManifest.xml"), $manifest)
    $msix = Join-Path $out "OpenNote-$Version-x64.msix"
    Invoke-Native $MakeAppx pack /d $stage /p $msix /o /h SHA256 | Out-Null
    Remove-Item $stage -Recurse -Force
}

Write-Host "== Installer"
if (-not $Iscc) {
    $Iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Iscc) { Write-Warning "ISCC.exe not found: skipping the installer." } else {
    Invoke-Native $Iscc /Q "/DAppVersion=$Version" "/DSourceDir=$app" "/DOutputDir=$out" (Join-Path $root "packaging\innosetup\OpenNote.iss")
}

Write-Host "== Done"
Get-ChildItem $out -File | Where-Object Name -like "*$Version*" | ForEach-Object { "{0,-40} {1,8:N2} MB" -f $_.Name, ($_.Length / 1MB) }
