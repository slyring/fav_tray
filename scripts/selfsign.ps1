<#
Self-sign and trust the release EXE for local development.

Usage (run in an elevated or normal PowerShell depending on whether you want machine-wide trust):
    .\selfsign.ps1 -ExePath "..\target\release\FavTray.exe"

What it does:
- Creates a self-signed Code Signing certificate in the CurrentUser\My store
- Exports the certificate and imports it into CurrentUser\Root and CurrentUser\TrustedPublisher
- Locates `signtool.exe` from Windows Kits and signs the given EXE using the new certificate

Notes:
- Importing into the LocalMachine trust stores requires elevation/administrative rights.
- Windows Defender / SmartScreen trust is reputation-based; a local trusted cert reduces warnings on your machine but won't affect other machines unless they also trust the cert.
#>

param(
    [string]$ExePath = "..\target\release\FavTray.exe",
    [string]$Subject = "CN=FavTray (dev)",
    [int]$Years = 5
)

function Find-Signtool {
    $roots = @( 
        "C:\\Program Files (x86)\\Windows Kits\\10\\bin",
        "C:\\Program Files (x86)\\Windows Kits\\8.1\\bin",
        "C:\\Program Files\\Windows Kits\\10\\bin"
    )
    foreach ($r in $roots) {
        if (Test-Path $r) {
            $found = Get-ChildItem -Path $r -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($found) { return $found.FullName }
        }
    }
    return $null
}

if (-not (Test-Path $ExePath)) {
    Write-Error "Exe not found: $ExePath"
    exit 1
}

Write-Host "Creating a self-signed code signing certificate ($Subject) ..."
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $Subject -NotAfter (Get-Date).AddYears($Years) -CertStoreLocation Cert:\CurrentUser\My -KeyExportPolicy Exportable -KeySpec Signature

if (-not $cert) { Write-Error "Failed to create certificate"; exit 1 }

$thumb = $cert.Thumbprint
Write-Host "Certificate created with thumbprint: $thumb"

$cerPath = Join-Path $env:TEMP "FavTray_cert.cer"
Export-Certificate -Cert $cert -FilePath $cerPath | Out-Null

Write-Host "Importing certificate into CurrentUser\Root and CurrentUser\TrustedPublisher (current user only) ..."
Import-Certificate -FilePath $cerPath -CertStoreLocation Cert:\CurrentUser\Root | Out-Null
Import-Certificate -FilePath $cerPath -CertStoreLocation Cert:\CurrentUser\TrustedPublisher | Out-Null

Write-Host "Locating signtool.exe ..."
$signtool = Find-Signtool
if (-not $signtool) {
    Write-Error "signtool.exe not found. Install Windows SDK or add signtool to PATH."
    exit 1
}
Write-Host "Using signtool: $signtool"

Write-Host "Signing $ExePath with certificate thumbprint $thumb ..."
& "$signtool" sign /fd SHA256 /sha1 $thumb /tr https://timestamp.digicert.com /td SHA256 "$ExePath"

if ($LASTEXITCODE -eq 0) {
    Write-Host "Sign succeeded"
} else {
    Write-Error "Sign failed (exit $LASTEXITCODE)"
}

Write-Host "Done. To remove the test cert later, run: `Get-ChildItem Cert:\CurrentUser\My | Where-Object {$_.Thumbprint -eq '$thumb'} | Remove-Item`"
