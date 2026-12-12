#Requires -Version 5.1
[CmdletBinding()]
param(
    [ValidateSet('setup','up','down','seed','test','preflight','demo','reset-demo')][string]$Command,
    [switch]$ConfirmReset,
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
try {
    if (!(Test-Path -LiteralPath .env)) {
        $bytes = New-Object byte[] 32
        $random = [Security.Cryptography.RandomNumberGenerator]::Create()
        try { $random.GetBytes($bytes) } finally { $random.Dispose() }
        $secret = [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
        $content = (Get-Content -LiteralPath .env.example -Raw).Replace('local-demo-change-this-setup-generates-a-new-secret', $secret)
        [IO.File]::WriteAllText((Join-Path $root '.env'), $content)
    }
    $environment = @{}
    Get-Content -LiteralPath .env | ForEach-Object {
        if ($_ -match '^([A-Z_][A-Z0-9_]*)=(.*)$') { $environment[$Matches[1]] = $Matches[2].Trim() }
    }
    $options = @('compose','-f','compose.yaml')
    if ($environment['GITHUB_MODE'] -eq 'real') {
        $pemPath = ([string]$environment['GITHUB_PEM_HOST_PATH']).Trim('"', "'")
        if (!$pemPath -or !(Test-Path -LiteralPath $pemPath -PathType Leaf)) {
            throw 'GITHUB_PEM_HOST_PATH deve apontar para o arquivo PEM da GitHub App.'
        }
        $options += @('-f', 'compose.github.yaml')
    }
    $port = if ($environment['APP_PORT']) { $environment['APP_PORT'] } else { '8080' }
    function Invoke-Compose {
        & docker @options @args
        if ($LASTEXITCODE -ne 0) { throw "Docker Compose retornou $LASTEXITCODE." }
    }
    switch ($Command) {
        setup {
            Invoke-Compose config -q
            Write-Output 'Configuração local validada. Rode o comando up.'
        }
        up {
            Invoke-Compose up -d --wait --wait-timeout 120 postgres
            Invoke-Compose exec -T postgres psql -U postgres -d erp_mock_db -v ON_ERROR_STOP=1 -f /docker-entrypoint-initdb.d/04-invoice-cancellations.sql
            Invoke-Compose exec -T postgres psql -U postgres -d erp_mock_db -v ON_ERROR_STOP=1 -f /docker-entrypoint-initdb.d/05-data-apps.sql
            $imageOptions = @('--build')
            if ($NoBuild) { $imageOptions = @('--no-build', '--pull', 'never') }
            Invoke-Compose up -d @imageOptions --wait --wait-timeout 180
            Write-Output "Portal: http://localhost:$port"
        }
        down { Invoke-Compose down }
        seed {
            Invoke-Compose exec -T portal enterprise-portal seed
            Invoke-Compose exec -T postgres psql -U postgres -d erp_mock_db -v ON_ERROR_STOP=1 -c "SELECT fixture.seed_demo((now() AT TIME ZONE 'America/Sao_Paulo')::date);"
        }
        test {
            $env:SANDBOX_BASE_URL = "http://localhost:$port"
            & node tests/integration/smoke.mjs
            if ($LASTEXITCODE -ne 0) { throw 'A integração falhou.' }
        }
        preflight {
            Invoke-Compose exec -T -e PREFLIGHT_ROLE=chat portal enterprise-portal preflight
            if ($environment['LLM_MODE'] -eq 'real') {
                Invoke-Compose exec -T -e PREFLIGHT_ROLE=agents dev enterprise-portal preflight
            }
            if ($environment['GITHUB_MODE'] -eq 'real') {
                Invoke-Compose exec -T -e PREFLIGHT_ROLE=github gateway enterprise-portal preflight
            }
        }
        demo {
            Write-Output "Abra http://localhost:$port e entre como comercial.keyuser, senha SandboxDemo!2026."
            Write-Output 'No Chatbot: Quantas notas fiscais foram emitidas hoje na filial 01?'
            Write-Output 'Depois: Quero um dashboard das notas fiscais em tempo real.'
            Write-Output 'Confirme a proposta e acompanhe o cartão no Development Hub.'
        }
        'reset-demo' {
            if (!$ConfirmReset -or $environment['GITHUB_MODE'] -eq 'real' -or $environment['LLM_MODE'] -eq 'real') {
                throw 'Para apagar os volumes, use modo mock e repita o comando com -ConfirmReset.'
            }
            Invoke-Compose down -v
            Invoke-Compose up -d --build --wait --wait-timeout 180
        }
    }
} finally {
    Pop-Location
}
