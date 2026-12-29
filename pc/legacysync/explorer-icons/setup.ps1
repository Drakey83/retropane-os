# LegacySync's Explorer icons put on this PC or taken off it (ADR-0037 L-A).
# legacysync.exe runs this as administrator from a folder only an
# administrator can write. Signing: a certificate made here, trusted by this
# PC alone, its key destroyed after the one signature.
param([ValidateSet('install','remove')][string]$Do, [string]$Package)
$ErrorActionPreference = 'Stop'
# No comma: Windows would quote the name, and the removal, comparing it,
# would leave the PC's trust behind (seen in the test Windows, 2026-12-26).
$name = 'CN=LegacySync Explorer icons (this PC only)'
$sys = "$env:SystemRoot\System32"
function Stores { foreach ($s in 'My','Root','TrustedPublisher') {
    $st = New-Object Security.Cryptography.X509Certificates.X509Store $s,'LocalMachine'; $st.Open('ReadWrite'); $st } }
function Remove-Certs([string]$Except) {
    foreach ($st in Stores) { foreach ($c in @($st.Certificates)) { if ($c.Subject -eq $name -and $c.Thumbprint -ne $Except) { $st.Remove($c) } }; $st.Close() } }
# Our packages in Windows' driver store: its copies are INF\oem<n>.inf.
function Get-Ours { Get-ChildItem "$env:SystemRoot\INF\oem*.inf" | Where-Object { Select-String -Path $_ -SimpleMatch 'ServiceBinary="%12%\UMDF\LegacySyncIcons.dll"' -Quiet } }
function Remove-Ours { foreach ($i in Get-Ours) {
    & "$sys\pnputil.exe" /delete-driver $i.Name /uninstall /force | Out-Host
    if ($LASTEXITCODE -notin 0,3010) { throw "Windows kept $($i.Name) (pnputil $LASTEXITCODE)" } } }
try {
    if ($Do -eq 'remove') {
        Remove-Ours; Remove-Certs ''
        foreach ($s in 'My','Root','TrustedPublisher') { if (Get-ChildItem "Cert:\LocalMachine\$s" | Where-Object Subject -eq $name) { throw "the certificate is still in $s" } }
        & "$sys\pnputil.exe" /scan-devices | Out-Null
        'removed'; exit 0
    }
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $name -FriendlyName 'LegacySync Explorer icons' -CertStoreLocation Cert:\LocalMachine\My -KeyExportPolicy NonExportable -NotAfter (Get-Date).AddYears(30) -TextExtension '2.5.29.19={critical}{text}ca=0'
    if ($cert.Subject -ne $name) { Remove-Item "Cert:\LocalMachine\My\$($cert.Thumbprint)" -DeleteKey; throw "Windows named the certificate $($cert.Subject)" }
    $public = New-Object Security.Cryptography.X509Certificates.X509Certificate2 (, $cert.RawData)
    try {
        foreach ($st in Stores) { if ($st.Name -ne 'My') { $st.Add($public) }; $st.Close() }
        $s = Set-AuthenticodeSignature -FilePath "$Package\legacysyncicons.cat" -Certificate $cert -HashAlgorithm SHA256
    } finally { Remove-Item "Cert:\LocalMachine\My\$($cert.Thumbprint)" -DeleteKey }
    if ($s.Status -ne 'Valid') { throw "the signature: $($s.Status) $($s.StatusMessage)" }
    Remove-Ours
    & "$sys\pnputil.exe" /add-driver "$Package\legacysyncicons.inf" /install | Out-Host
    # 259: added, and no Axim is plugged in now; 3010: after a restart.
    if ($LASTEXITCODE -notin 0,259,3010) { throw "Windows refused the package (pnputil $LASTEXITCODE)" }
    if (-not (Get-Ours)) { throw 'Windows has no trace of the package' }
    Remove-Certs $cert.Thumbprint
    'installed'; exit 0
} catch {
    "failed: $($_.Exception.Message)"
    # Nothing half done stays: without the package, no trust either.
    if (-not (Get-Ours)) { Remove-Certs '' }
    exit 1
}
