param(
    [string]$Tag,
    [string]$Compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
)

$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $metadata = cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
    $version = $metadata.packages[0].version
    if ($Tag -and $Tag -cne "v$version") {
        throw "Tag $Tag does not match Cargo.toml version $version"
    }

    $target = 'x86_64-pc-windows-msvc'
    $name = "rbar-v$version-$target"
    $exe = "target\$target\release\rbar.exe"
    if (!(Test-Path -LiteralPath $exe)) { throw "Missing release build: $exe" }
    if (!(Test-Path -LiteralPath $Compiler)) {
        $Compiler = (Get-Command ISCC.exe -ErrorAction Stop).Source
    }

    New-Item -ItemType Directory -Path dist -Force | Out-Null
    $portable = "dist\$name.exe"
    $setup = "dist\$name-setup.exe"
    Copy-Item -LiteralPath $exe -Destination $portable -Force
    Compress-Archive -LiteralPath $exe, 'README.md' -DestinationPath "dist\$name.zip" -Force
    & $Compiler "/DAppVersion=$version" 'installer\rbar.iss'
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $setup)) {
        throw 'Inno Setup failed to build the installer'
    }

    function Get-Sha256Hex([string]$Path) {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            $sha = [System.Security.Cryptography.SHA256]::Create()
            try {
                ([System.BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
            } finally {
                $sha.Dispose()
            }
        } finally {
            $stream.Dispose()
        }
    }
    $downloadBase = "https://github.com/Serein-sz/rbar/releases/download/v$version"
    $manifest = [ordered]@{
        version = $version
        assets = [ordered]@{
            installer = [ordered]@{
                url = "$downloadBase/$name-setup.exe"
                sha256 = Get-Sha256Hex $setup
                size = (Get-Item -LiteralPath $setup).Length
            }
            portable = [ordered]@{
                url = "$downloadBase/$name.exe"
                sha256 = Get-Sha256Hex $portable
                size = (Get-Item -LiteralPath $portable).Length
            }
        }
    }
    $manifestPath = Join-Path (Get-Location) 'dist\latest.json'
    $json = $manifest | ConvertTo-Json -Depth 5
    [System.IO.File]::WriteAllText($manifestPath, $json, [System.Text.UTF8Encoding]::new($false))
} finally {
    Pop-Location
}
