param(
    [Parameter(Mandatory)]
    [uri]$Origin
)
$ErrorActionPreference = 'Stop'
if (!$Origin.IsAbsoluteUri -or $Origin.UserInfo -or $Origin.Query -or $Origin.Fragment -or $Origin.AbsolutePath -ne '/' -or
    ($Origin.Scheme -ne 'https' -and ($Origin.Scheme -ne 'http' -or $Origin.Host -ne '127.0.0.1'))) {
    throw 'Enter the dashboard HTTPS origin, or the localhost demo origin for testing.'
}
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $env:VITE_LEDGERLIT_ONLINE_DEMO_URL = $Origin.GetLeftPart([UriPartial]::Authority)
    node node_modules/vite/bin/vite.js build --configLoader runner --outDir tmp/online-demo-windows-ui --emptyOutDir
    if ($LASTEXITCODE -ne 0) { throw 'The demo frontend failed to build.' }
    $csp = "default-src 'self'; img-src 'self' data:; connect-src ipc: http://ipc.localhost $env:VITE_LEDGERLIT_ONLINE_DEMO_URL; object-src 'none'; base-uri 'none'"
    $env:TAURI_CONFIG = @{
        identifier = 'in.ledgerlit.online-demo-preview'
        productName = 'LedgerLit Online Demo'
        build = @{ frontendDist = '../tmp/online-demo-windows-ui' }
        app = @{
            security = @{ csp = $csp }
            windows = @(@{ label = 'main'; title = 'LedgerLit Online Demo'; width = 1260; height = 850 })
        }
        plugins = @{ updater = @{ endpoints = @() } }
    } | ConvertTo-Json -Depth 10 -Compress
    cargo build --manifest-path src-tauri/Cargo.toml --release --locked --offline --bin ledgerlit
    if ($LASTEXITCODE -ne 0) { throw 'The Windows demo failed to build.' }
    $out = 'output/LedgerLit-Online-Demo'
    New-Item -ItemType Directory -Force $out | Out-Null
    Copy-Item -LiteralPath 'src-tauri/target/release/ledgerlit.exe' -Destination "$out/LedgerLit-Online-Demo.exe"
} finally {
    Remove-Item Env:VITE_LEDGERLIT_ONLINE_DEMO_URL -ErrorAction SilentlyContinue
    Remove-Item Env:TAURI_CONFIG -ErrorAction SilentlyContinue
    Pop-Location
}
