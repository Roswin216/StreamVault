param(
    [switch]$RebuildWeb,
    [switch]$Test
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $RepoRoot

# 1. Always build the frontend so rust-embed never packages a stale dist bundle.
Write-Host "[1/2] Building StreamVault React frontend..." -ForegroundColor Cyan
Push-Location "$RepoRoot\apps\web"
try {
    if (-not (Test-Path "node_modules")) {
        npm install --no-audit --no-fund
        if ($LASTEXITCODE -ne 0) { throw "npm install failed with exit code $LASTEXITCODE" }
    }
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "npm run build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

# 2. Pick MSVC if installed, otherwise Rust GNU + llvm-dlltool + lld
$hasMsvc = $null -ne (Get-Command link.exe -ErrorAction SilentlyContinue)
$cargoArgs = @()

if (-not $hasMsvc) {
    $cargoArgs += "+stable-x86_64-pc-windows-gnu"
    $dlltool = (Get-Command llvm-dlltool.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue)
    if (-not $dlltool) {
        $searchRoots = @(
            "$env:LOCALAPPDATA\Android\Sdk\ndk",
            "C:\Program Files\LLVM\bin",
            "C:\msys64\clang64\bin"
        )
        foreach ($r in $searchRoots) {
            if (Test-Path $r) {
                $found = Get-ChildItem $r -Recurse -Filter "llvm-dlltool.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
                if ($found) {
                    $dlltool = $found.FullName
                    break
                }
            }
        }
    }
    if (-not $dlltool) {
        throw "No llvm-dlltool.exe found for Windows GNU build. Install LLVM or the Android NDK toolchain."
    }
    $sysroot = (& rustc +stable-x86_64-pc-windows-gnu --print sysroot)
    $lld = Join-Path $sysroot "lib\rustlib\x86_64-pc-windows-gnu\bin\gcc-ld\ld.lld.exe"
    if (-not (Test-Path $lld)) { throw "Rust GNU lld not found: $lld" }
    Write-Host "Using GNU toolchain + llvm-dlltool + ld.lld" -ForegroundColor DarkGray
    $env:RUSTFLAGS = "-C dlltool=$dlltool -C linker-flavor=ld -C linker=$lld"
}

if ($Test) {
    Write-Host "[2/2] Running workspace tests..." -ForegroundColor Cyan
    & cargo @cargoArgs test --workspace --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Host "[2/2] Building native Windows Desktop client (StreamVault.exe) & CLI (streamvault.exe)..." -ForegroundColor Cyan
    & cargo @cargoArgs build --release --locked -p streamvault-desktop -p streamvault-cli
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    # Copy WebView2Loader.dll next to StreamVault.exe when linked dynamically (Windows GNU)
    $wv2Dll = Get-ChildItem "$RepoRoot\target\release\build\webview2-com-sys" -Recurse -Filter "WebView2Loader.dll" -ErrorAction SilentlyContinue |
        Where-Object { $_.DirectoryName -match '\\x64$' } | Select-Object -First 1
    if ($wv2Dll) {
        Copy-Item $wv2Dll.FullName "$RepoRoot\target\release\WebView2Loader.dll" -Force
    }
    Write-Host "`nDone!" -ForegroundColor Green
    Write-Host "  Native Windows Client: .\target\release\StreamVault.exe" -ForegroundColor Cyan
    Write-Host "  CLI Tool:              .\target\release\streamvault-cli.exe --help" -ForegroundColor Cyan
}
