# Verify only the product we built. No desktop input, client discovery or
# changes to a running instance. Native UI checks run on an isolated window.
param([switch]$Package, [string]$Directory = $PSScriptRoot, [switch]$PrepareUpdate)
$ErrorActionPreference = 'Stop'
$Directory = (Resolve-Path -LiteralPath $Directory).Path
$binary = Join-Path $Directory 'Strata.exe'
$sidecar = "$binary.sha256"
$version = (Get-Item -LiteralPath $binary).VersionInfo
if ($version.ProductName -ne 'Strata' -or $version.FileDescription -ne 'Strata' -or
    $version.OriginalFilename -ne 'Strata.exe' -or $version.FileVersion -notmatch '^\d+\.\d+\.\d+$' -or
    $version.FileVersion -ne $version.ProductVersion) {
    throw 'Unexpected product or version'
}
$hash = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath $sidecar -Raw).Trim() -ne "$hash  Strata.exe") {
    throw 'Executable checksum mismatch'
}
$contents = [IO.File]::ReadAllBytes($binary)
$header = [BitConverter]::ToInt32($contents, 60)
if ([BitConverter]::ToUInt32($contents, $header) -ne 0x4550 -or
    [BitConverter]::ToUInt16($contents, $header + 4) -ne 0x8664 -or
    [BitConverter]::ToUInt16($contents, $header + 24) -ne 0x20b -or
    [BitConverter]::ToUInt16($contents, $header + 92) -ne 2) {
    throw 'Unexpected image signature, architecture or subsystem'
}
$probe = Start-Process -FilePath $binary -ArgumentList '--self-test' -WindowStyle Hidden -PassThru
if (-not $probe.WaitForExit(20000)) { throw 'Strata diagnostic timed out' }
if ($probe.ExitCode -ne 0) { throw "Native check failed ($($probe.ExitCode))" }
Write-Output "Strata $($version.FileVersion) Win64 GUI SHA-256 $hash"
Write-Output 'Product resources, native UI and checksum passed'
if ($Package) {
    $archive = Join-Path $Directory "Strata-$($version.FileVersion)-win64.zip"
    $files = @($binary, $sidecar, (Join-Path $PSScriptRoot 'LICENSE'), (Join-Path $PSScriptRoot 'THIRD-PARTY-NOTICES.txt'))
    foreach ($path in $files) {
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing release file: $path" }
    }
    $notice = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'THIRD-PARTY-NOTICES.txt') -TotalCount 1
    if ($notice -ne "Strata $($version.FileVersion) | Third-party notices") {
        throw 'The notice file and executable versions do not match. Review the dependency notices before packaging.'
    }
    Compress-Archive -LiteralPath $files -DestinationPath $archive -Force
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($archive)
    try {
        if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected archive contents' }
        foreach ($path in $files) {
            $entry = $zip.GetEntry([IO.Path]::GetFileName($path))
            if ($null -eq $entry) { throw 'Missing file in the archive' }
            $stream = $entry.Open()
            try {
                if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne
                    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash) {
                    throw 'Archive content mismatch'
                }
            } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
    $digest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -LiteralPath "$archive.sha256" -Value "$digest  $([IO.Path]::GetFileName($archive))" -Encoding ascii
    Write-Output "Verified $archive SHA-256 $digest"
}
if ($PrepareUpdate) {
    # Local files only. Host latest.json and <version>/Strata.exe under the
    # HTTPS directory supplied to build.ps1. Nothing is uploaded by the script.
    if ($contents.Length -lt 65536 -or $contents.Length -gt 48MB) {
        throw 'Unexpected package size for the updater'
    }
    $target = Join-Path $Directory 'updates'
    $versionDir = Join-Path $target $version.FileVersion
    [void][IO.Directory]::CreateDirectory($versionDir)
    foreach ($path in $binary, $sidecar) {
        $dest = Join-Path $versionDir ([IO.Path]::GetFileName($path))
        $sourceHash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
        if (!(Test-Path -LiteralPath $dest)) {
            [IO.File]::Copy($path, $dest, $false)
        }
        if ((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ne $sourceHash) {
            throw "A different package is already staged in $versionDir. Stage each release in a new directory."
        }
    }
    $staged = Join-Path $versionDir 'Strata.exe'
    if ((Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ne $hash) {
        throw 'Staged executable changed during packaging'
    }
    $json = [ordered]@{
        product='Strata'
        platform='windows-x64'
        version=$version.FileVersion
        file='Strata.exe'
        size=$contents.Length
        sha256=$hash
    } | ConvertTo-Json
    $manifest = Join-Path $target 'latest.json'
    $temp = Join-Path $target ([Guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::WriteAllText($temp, $json, [Text.UTF8Encoding]::new($false))
        if (Test-Path -LiteralPath $manifest) {
            $old = Get-Content -LiteralPath $manifest -Raw -Encoding UTF8 | ConvertFrom-Json
            if ($old.product -ne 'Strata' -or $old.platform -ne 'windows-x64' -or
                [version]$old.version -gt [version]$version.FileVersion) {
                throw 'Refusing to replace an unrelated or newer version manifest'
            }
            # In PowerShell a bare $null coerces to an empty path here.
            [IO.File]::Replace($temp, $manifest, [System.Management.Automation.Language.NullString]::Value)
        } else {
            [IO.File]::Move($temp, $manifest)
        }
    } finally {
        if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
    }
    Write-Output "Staged local Strata update files at $target (no upload)."
}
