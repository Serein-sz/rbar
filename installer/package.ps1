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
    Compress-Archive -LiteralPath $exe, 'README.md' -DestinationPath "dist\$name.zip" -Force
    & $Compiler "/DAppVersion=$version" 'installer\rbar.iss'
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath "dist\$name-setup.exe")) {
        throw 'Inno Setup failed to build the installer'
    }
} finally {
    Pop-Location
}
