$ErrorActionPreference = 'Stop'
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    $hostTarget = rustc -vV | Select-String '^host: x86_64-pc-windows-msvc$'
    if (!$hostTarget) { throw 'Use x86_64-pc-windows-msvc.' }
    cargo build --locked --release -p dev-orchestrator
    if ($LASTEXITCODE) { throw 'Cargo build failed.' }
    $exe = Get-Item -LiteralPath 'target/release/dev-orchestrator.exe'
    $version = $exe.VersionInfo.ProductVersion
    if (!$version -or $exe.VersionInfo.ProductName -ne 'Dev Orchestrator') { throw 'Missing Windows resources.' }
    $archive = "target/Dev-Orchestrator-$version-windows-x64.zip"
    Compress-Archive -LiteralPath $exe.FullName, 'README.md' -DestinationPath $archive -Force
    Get-FileHash -LiteralPath $archive -Algorithm SHA256 | Format-List
} finally {
    Pop-Location
}
