# Signs one Windows file with Azure Artifact Signing: what dx runs on each
# installer it makes (Dioxus.toml's [bundle.windows] sign_command), the
# .msi and the NSIS setup .exe. The release workflow's Windows job sets it
# up (docs/guides/native-apps.md, "Signing the Windows app"):
#
#   SANDHOUSE_SIGNTOOL        signtool.exe, from the Windows SDK
#   SANDHOUSE_SIGN_DLIB       Azure.CodeSigning.Dlib.dll (x64), from the
#                             Microsoft.ArtifactSigning.Client package
#   SANDHOUSE_SIGN_METADATA   metadata.json: the account's endpoint, name
#                             and certificate profile
#
# The dlib signs in to Azure as whoever `az login` is (the workflow logs in
# through GitHub's OIDC, and this script again before each file; see
# below). Without the three, it leaves the file unsigned,
# for building on a machine with no signing set up; with
# SANDHOUSE_REQUIRE_SIGNING=true (tagged releases) that's an error.
param([Parameter(Mandatory = $true)][string]$File)
$ErrorActionPreference = 'Stop'

$signtool = $env:SANDHOUSE_SIGNTOOL
$dlib = $env:SANDHOUSE_SIGN_DLIB
$metadata = $env:SANDHOUSE_SIGN_METADATA
if (-not $signtool -or -not $dlib -or -not $metadata) {
    if ($env:SANDHOUSE_REQUIRE_SIGNING -eq 'true') {
        Write-Error "sign.ps1: SANDHOUSE_SIGNTOOL, _SIGN_DLIB and _SIGN_METADATA are needed to sign $File"
        exit 1
    }
    Write-Host "sign.ps1: signing isn't set up; leaving $File unsigned"
    exit 0
}

# In GitHub Actions, log in to Azure again with a fresh OIDC token first.
# The token from the workflow's own login step lasts five minutes, and
# compiling the app before dx gets to signing takes far longer, so by then
# the Azure CLI can't trade it for a signing token any more ("AADSTS700024:
# Client assertion is not within its valid time range").
if ($env:ACTIONS_ID_TOKEN_REQUEST_URL -and $env:AZURE_CLIENT_ID -and $env:AZURE_TENANT_ID) {
    $oidc = Invoke-RestMethod -Uri "$($env:ACTIONS_ID_TOKEN_REQUEST_URL)&audience=api://AzureADTokenExchange" `
        -Headers @{ Authorization = "bearer $($env:ACTIONS_ID_TOKEN_REQUEST_TOKEN)" }
    & az login --service-principal --username $env:AZURE_CLIENT_ID --tenant $env:AZURE_TENANT_ID `
        --federated-token $oidc.value --allow-no-subscriptions --output none
    if ($LASTEXITCODE -ne 0) {
        Write-Error "sign.ps1: az login with a fresh OIDC token failed"
        exit $LASTEXITCODE
    }
}

# The certificate lasts three days; the timestamp is what keeps the
# signature good after that.
& $signtool sign /v /fd SHA256 /tr 'http://timestamp.acs.microsoft.com' /td SHA256 `
    /dlib $dlib /dmdf $metadata $File
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Chains to a root Windows trusts, as SmartScreen will check.
& $signtool verify /pa /v $File
exit $LASTEXITCODE
