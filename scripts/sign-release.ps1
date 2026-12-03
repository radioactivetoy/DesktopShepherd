# Signs a published release so the in-app updater will install it.
#
#   .\scripts\sign-release.ps1 v1.0.12
#
# Run it after the release workflow has published the tag. It downloads the release's
# SHA256SUMS.txt, checks it against the setup file, signs the list with the private key kept on
# this PC (never in the repository, never on GitHub) and uploads SHA256SUMS.txt.sig to the release.
# Without that file the app does not install the update by itself (it opens the release page).
#
# The key: %USERPROFILE%\DesktopShepherd-signing\release-signing-key.pem (ECDSA P-256). Keep a
# backup copy somewhere safe (e.g. a USB stick or a password manager). Its public half is built
# into the app (src/update.rs, RELEASE_KEY).
param([Parameter(Mandatory = $true)][string]$Tag)
$ErrorActionPreference = 'Stop'

$keyFile = Join-Path $env:USERPROFILE 'DesktopShepherd-signing\release-signing-key.pem'
if (-not (Test-Path $keyFile)) { throw "Signing key not found: $keyFile" }

$work = Join-Path ([IO.Path]::GetTempPath()) "ds-sign-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory $work | Out-Null
try {
    $ver = $Tag.TrimStart('v')
    $setup = "DesktopShepherd-Setup-$ver.exe"
    gh release download $Tag --repo radioactivetoy/DesktopShepherd --dir $work --pattern SHA256SUMS.txt --pattern $setup
    if ($LASTEXITCODE -ne 0) { throw "Could not download the release files of $Tag" }

    # The list must really describe the published setup file.
    $sumsPath = Join-Path $work 'SHA256SUMS.txt'
    $line = Get-Content $sumsPath | Where-Object { $_ -match "^\s*([0-9a-fA-F]{64})\s+\*?$([regex]::Escape($setup))\s*$" } | Select-Object -First 1
    if (-not $line) { throw "$setup is not in SHA256SUMS.txt" }
    $want = $Matches[1].ToLower()
    $got = (Get-FileHash (Join-Path $work $setup) -Algorithm SHA256).Hash.ToLower()
    if ($want -ne $got) { throw "SHA256SUMS.txt does not match the published setup file" }

    $ecdsa = [System.Security.Cryptography.ECDsa]::Create()
    $ecdsa.ImportFromPem((Get-Content $keyFile -Raw))
    $sig = $ecdsa.SignData([IO.File]::ReadAllBytes($sumsPath), [System.Security.Cryptography.HashAlgorithmName]::SHA256)
    $sigPath = Join-Path $work 'SHA256SUMS.txt.sig'
    Set-Content -Path $sigPath -Value (($sig | ForEach-Object { $_.ToString('x2') }) -join '') -NoNewline -Encoding ascii

    gh release upload $Tag $sigPath --repo radioactivetoy/DesktopShepherd --clobber
    if ($LASTEXITCODE -ne 0) { throw "Could not upload the signature" }
    "Signed $Tag"
} finally {
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
