# Sign the Windows binary with Authenticode (signtool), then verify it.
#
# Entry point for the Certum open source code signing certificate. Not wired
# to a certificate yet: the certificate must be available in the runner's
# certificate store (for Certum SimplySign, after the SimplySign Desktop
# login), identified by its SHA-1 thumbprint in WINDOWS_SIGNING_CERT_SHA1.
#
# Tested with a self-signed certificate: a binary built by
# `bun build --compile` still runs and passes the test suite after signing.
param(
  [Parameter(Mandatory = $true)][string]$Path
)
$ErrorActionPreference = 'Stop'

$thumbprint = $env:WINDOWS_SIGNING_CERT_SHA1
if (-not $thumbprint) { throw 'WINDOWS_SIGNING_CERT_SHA1 is not set' }
$timestamp = if ($env:WINDOWS_SIGNING_TIMESTAMP_URL) { $env:WINDOWS_SIGNING_TIMESTAMP_URL } else { 'http://time.certum.pl' }

# TODO(certum): make the certificate available here (SimplySign login), e.g.
# install SimplySign Desktop and log in with credentials from secrets.

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" |
  Sort-Object FullName -Descending | Select-Object -First 1
if (-not $signtool) { throw 'signtool.exe not found' }

& $signtool.FullName sign /sha1 $thumbprint /fd SHA256 /tr $timestamp /td SHA256 $Path
if ($LASTEXITCODE -ne 0) { throw "signtool sign failed ($LASTEXITCODE)" }
& $signtool.FullName verify /pa /v $Path
if ($LASTEXITCODE -ne 0) { throw "signtool verify failed ($LASTEXITCODE)" }
