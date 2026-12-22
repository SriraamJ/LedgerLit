$ErrorActionPreference = 'Stop'
$keyDirectory = Join-Path $env:LOCALAPPDATA 'LedgerLitReleaseSigning'
$key = Join-Path $keyDirectory 'updater.key'
$passwordFile = Join-Path $keyDirectory 'updater-password.dpapi'
if (!(Test-Path -LiteralPath $key) -or !(Test-Path -LiteralPath $passwordFile)) {
    throw 'The LedgerLit updater signing key and its Windows-protected password are required.'
}

$password = ConvertTo-SecureString (Get-Content -Raw -LiteralPath $passwordFile)
$env:TAURI_SIGNING_PRIVATE_KEY = $key
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = [System.Net.NetworkCredential]::new('', $password).Password
try {
    npm run build:windows
    if ($LASTEXITCODE -ne 0) { throw 'The signed Windows build failed.' }
} finally {
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY -ErrorAction SilentlyContinue
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue
}
