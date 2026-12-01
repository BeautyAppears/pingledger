[CmdletBinding()]
param(
    [string]$SourceExe
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$packagePath = Join-Path $root 'package.json'
$version = (Get-Content $packagePath -Raw | ConvertFrom-Json).version

if ([string]::IsNullOrWhiteSpace($SourceExe)) {
    $SourceExe = Join-Path $root 'release/pingledger.exe'
}
else {
    $SourceExe = (Resolve-Path -LiteralPath $SourceExe).Path
}
if (-not (Test-Path -LiteralPath $SourceExe)) {
    throw 'pingledger.exe not found. Run "npm run build:app" first, or pass -SourceExe.'
}

$stage = Join-Path $root 'release/pingledger'
$zip = Join-Path $root "release/pingledger-v$version.zip"
$checksum = "$zip.sha256"

Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $checksum -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $stage -Force | Out-Null

Copy-Item -LiteralPath $SourceExe -Destination (Join-Path $stage 'pingledger.exe')
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE')

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$stream = [System.IO.File]::Open($zip, [System.IO.FileMode]::Create)
try {
    $archive = [System.IO.Compression.ZipArchive]::new(
        $stream,
        [System.IO.Compression.ZipArchiveMode]::Create,
        $true
    )
    try {
        foreach ($name in @('pingledger.exe', 'LICENSE')) {
            [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $archive,
                (Join-Path $stage $name),
                "pingledger/$name",
                [System.IO.Compression.CompressionLevel]::Optimal
            ) | Out-Null
        }
    }
    finally {
        $archive.Dispose()
    }
}
finally {
    $stream.Dispose()
}

$readArchive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
    $names = @($readArchive.Entries | ForEach-Object { $_.FullName })
}
finally {
    $readArchive.Dispose()
}

$expected = @('pingledger/pingledger.exe', 'pingledger/LICENSE')
foreach ($name in $expected) {
    if ($names -notcontains $name) {
        throw "ZIP is missing required entry: $name"
    }
}
if ($names.Count -ne $expected.Count) {
    throw "ZIP contains unexpected entries: $($names -join ', ')"
}
foreach ($name in $names) {
    if ($name.Contains('\')) {
        throw "ZIP entry uses a backslash: $name"
    }
}

$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower()
Set-Content -LiteralPath $checksum -Value "$hash  pingledger-v$version.zip" -Encoding ascii

Write-Host "Created $zip"
Write-Host "SHA256 $hash"
