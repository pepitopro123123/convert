<#
.SYNOPSIS
Packages the Windows x64 release assets for the native Rust port.

.DESCRIPTION
Builds (or reuses) the release binaries and writes the exact asset set published on
GitHub Releases:

  convert-gui.exe, convert-rs.exe, convert-gui.ico
  convert-v<version>-windows-x64.zip   portable bundle (versioned)
  convert-windows-x64.zip              portable bundle (stable alias)
  convert-v<version>-sources.zip       Rust-only source archive via git archive
  SHA256SUMS.txt                       lowercase SHA-256 of every asset except itself

By default the release workspace is built from source and target\release is packaged.
Use -SkipBuild to package the already installed binaries from %USERPROFILE%\.local\bin.

.EXAMPLE
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -Version 0.1.0

.EXAMPLE
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -Version 0.1.0 -SkipBuild
#>
[CmdletBinding()]
param(
    [string]$Version = '0.1.0',
    [string]$Tag = '',
    [string]$BinDir = (Join-Path $env:USERPROFILE '.local\bin'),
    [string]$IconPath = '',
    [string]$OutputDir = '',
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$repoRoot = Split-Path -Parent $PSScriptRoot
$Version = $Version.Trim().TrimStart([char[]]'vV')
if ($Version -notmatch '^\d+\.\d+\.\d+([-.+][0-9A-Za-z.+-]+)?$') {
    throw "Version '$Version' is not valid SemVer (expected X.Y.Z)."
}
if ([string]::IsNullOrWhiteSpace($Tag)) { $Tag = "v$Version" }
if ([string]::IsNullOrWhiteSpace($IconPath)) { $IconPath = Join-Path $BinDir 'convert-gui.ico' }
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot "target\release-assets\v$Version"
}

if (-not $SkipBuild) {
    Write-Host 'Building release workspace...'
    Push-Location $repoRoot
    try {
        & cargo build --release --workspace
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --workspace failed with exit code $LASTEXITCODE."
        }
    } finally {
        Pop-Location
    }
}

if ($SkipBuild) {
    $binSource = $BinDir
} else {
    $binSource = Join-Path $repoRoot 'target\release'
}
$gui = Join-Path $binSource 'convert-gui.exe'
$cli = Join-Path $binSource 'convert-rs.exe'
$readme = Join-Path $repoRoot 'README.md'
$license = Join-Path $repoRoot 'LICENSE'
foreach ($required in @($gui, $cli, $IconPath, $readme, $license)) {
    if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "Required file not found: $required"
    }
}

function Get-Sha256Lower {
    param([string]$Path)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function New-ZipArchive {
    param([string]$ZipPath, [object[]]$Entries)
    if (Test-Path -LiteralPath $ZipPath) { Remove-Item -LiteralPath $ZipPath -Force }
    $stream = [System.IO.File]::Open($ZipPath, [System.IO.FileMode]::CreateNew)
    try {
        $archive = [System.IO.Compression.ZipArchive]::new($stream, [System.IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($entry in $Entries) {
                [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive,
                    [string]$entry[1],
                    [string]$entry[0],
                    [System.IO.Compression.CompressionLevel]::Optimal
                )
            }
        } finally {
            $archive.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
}

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

Copy-Item -LiteralPath $gui -Destination (Join-Path $OutputDir 'convert-gui.exe') -Force
Copy-Item -LiteralPath $cli -Destination (Join-Path $OutputDir 'convert-rs.exe') -Force
Copy-Item -LiteralPath $IconPath -Destination (Join-Path $OutputDir 'convert-gui.ico') -Force

$bundleName = "convert-v${Version}-windows-x64.zip"
$aliasName = 'convert-windows-x64.zip'
$sourceName = "convert-v${Version}-sources.zip"
$bundlePrefix = "convert-v${Version}"

New-ZipArchive -ZipPath (Join-Path $OutputDir $bundleName) -Entries @(
    @("$bundlePrefix/convert-gui.exe", $gui),
    @("$bundlePrefix/convert-rs.exe", $cli),
    @("$bundlePrefix/convert-gui.ico", $IconPath),
    @("$bundlePrefix/README.md", $readme),
    @("$bundlePrefix/LICENSE", $license)
)
Copy-Item -LiteralPath (Join-Path $OutputDir $bundleName) -Destination (Join-Path $OutputDir $aliasName) -Force

# Prefer the release tag when it exists so the archive matches the tagged tree; fall back to HEAD.
Push-Location $repoRoot
try {
    & git rev-parse -q --verify "refs/tags/$Tag" | Out-Null
    if ($LASTEXITCODE -eq 0) {
        $sourceRef = $Tag
    } else {
        Write-Warning "Tag $Tag not found; archiving HEAD instead."
        $sourceRef = 'HEAD'
    }
    $sourceZip = Join-Path $OutputDir $sourceName
    if (Test-Path -LiteralPath $sourceZip) { Remove-Item -LiteralPath $sourceZip -Force }
    & git archive --format=zip "--prefix=$bundlePrefix/" -o $sourceZip $sourceRef
    if ($LASTEXITCODE -ne 0) { throw "git archive failed with exit code $LASTEXITCODE." }
} finally {
    Pop-Location
}

$assetNames = @(
    'convert-gui.exe',
    'convert-rs.exe',
    'convert-gui.ico',
    $bundleName,
    $aliasName,
    $sourceName
)
$sums = New-Object System.Collections.Generic.List[string]
foreach ($name in $assetNames) {
    $path = Join-Path $OutputDir $name
    $sums.Add(("{0}  {1}" -f (Get-Sha256Lower $path), $name))
}
$sumsPath = Join-Path $OutputDir 'SHA256SUMS.txt'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($sumsPath, (($sums -join "`n") + "`n"), $utf8NoBom)

Write-Host "Release assets for v$Version written to $OutputDir"
Get-ChildItem -LiteralPath $OutputDir -File | Sort-Object Name | ForEach-Object {
    '{0,12}  {1}' -f $_.Length, $_.Name
}
