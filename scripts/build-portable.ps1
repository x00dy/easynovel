$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$originalFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
Push-Location -LiteralPath $project
try {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "$originalFlags -C target-feature=+crt-static".Trim()
    cargo build --release --locked --features portable --target $target
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed with exit code $LASTEXITCODE." }
    New-Item -ItemType Directory -Path 'dist' -Force | Out-Null
    Copy-Item -LiteralPath "target/$target/release/easynovell.exe" -Destination 'dist/EasyNovell-Portable.exe'
    Get-Item -LiteralPath 'dist/EasyNovell-Portable.exe' | Select-Object FullName, Length
}
finally {
    if ($null -eq $originalFlags) {
        Remove-Item Env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS -ErrorAction SilentlyContinue
    } else {
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $originalFlags
    }
    Pop-Location
}
