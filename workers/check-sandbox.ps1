#Requires -Version 7.2
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$verification = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot 'verify-artifact.mjs')).Path

$scenarios = @(
    @{ fixture = 'skills/templates/invoice-dashboard.tsx'; profile = 'invoice_dashboard'; expected = 0 },
    @{ fixture = 'skills/templates/purchase-export.json'; profile = 'purchase_export'; expected = 0 },
    @{ fixture = 'workers/fixtures/invalid-dashboard.tsx'; profile = 'invoice_dashboard'; expected = 2 }
)
foreach ($case in $scenarios) {
    $fixture = (Resolve-Path -LiteralPath (Join-Path $root $case.fixture)).Path
    docker run --rm --network=none --read-only --cap-drop=ALL --security-opt=no-new-privileges --user=1000:1000 --memory=128m --cpus=0.5 --pids-limit=64 --tmpfs /tmp:rw,noexec,nosuid,nodev,size=8m --mount "type=bind,source=$verification,target=/tmp/verify-artifact.mjs,readonly" --mount "type=bind,source=$fixture,target=/tmp/artifact,readonly" node:24-alpine node /tmp/verify-artifact.mjs $case.profile
    if ($LASTEXITCODE -ne $case.expected) {
        throw "Verificador retornou $LASTEXITCODE para $($case.fixture). Esperado: $($case.expected)."
    }
}
