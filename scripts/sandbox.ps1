#Requires -Version 5.1
[CmdletBinding()]
param(
    [ValidateSet('setup','up','down','seed','test','preflight','outlook','demo','reset-demo')][string]$Command,
    [switch]$ConfirmReset,
    [switch]$NoBuild,
    [guid]$OutlookClientId = [guid]::Empty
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
            $databases = @(Invoke-Compose exec -T postgres psql -U postgres -d postgres -Atq -v ON_ERROR_STOP=1 -c "SELECT datname FROM pg_database WHERE datname IN ('erp_mock_db','espelho_bi')")
            if ($databases -contains 'erp_mock_db' -and $databases -notcontains 'espelho_bi') {
                Invoke-Compose stop portal mcp spec dev qa gateway merge
                Invoke-Compose exec -T postgres psql -U postgres -d postgres -v ON_ERROR_STOP=1 -c 'ALTER DATABASE erp_mock_db RENAME TO espelho_bi'
            }
            $envPath = Join-Path $root '.env'
            $envText = [IO.File]::ReadAllText($envPath)
            $updated = [regex]::Replace($envText, '(?m)^(ERP_DATABASE_URL=[^\r\n]*@postgres(?::5432)?/)erp_mock_db(?=[?"''\s]|$)', '${1}espelho_bi')
            if ($updated -ne $envText) {
                [IO.File]::WriteAllText($envPath, $updated)
            }
            foreach ($sql in '03-seed.sql','04-invoice-cancellations.sql','05-data-apps.sql','06-bi.sql','07-bi-seed.sql') {
                Invoke-Compose exec -T postgres psql -U postgres -d espelho_bi -v ON_ERROR_STOP=1 -f "/docker-entrypoint-initdb.d/$sql"
            }
            $imageOptions = @('--build')
            if ($NoBuild) { $imageOptions = @('--no-build', '--pull', 'never') }
            Invoke-Compose up -d @imageOptions --wait --wait-timeout 180
            Write-Output "Portal: http://localhost:$port"
        }
        down { Invoke-Compose down }
        seed {
            Invoke-Compose exec -T portal enterprise-portal seed
            Invoke-Compose exec -T postgres psql -U postgres -d espelho_bi -v ON_ERROR_STOP=1 -c "SELECT fixture.seed_bi((now() AT TIME ZONE 'America/Sao_Paulo')::date);"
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
        outlook {
            if ($OutlookClientId -eq [guid]::Empty) {
                Invoke-Compose exec -T portal enterprise-portal outlook-check
                break
            }
            Invoke-Compose run --rm --no-deps -T -e 'OUTLOOK_MODE=real' -e "OUTLOOK_CLIENT_ID=$OutlookClientId" portal outlook-check
            $envPath = Join-Path $root '.env'
            $original = [IO.File]::ReadAllText($envPath)
            $updated = $original
            foreach ($setting in 'OUTLOOK_MODE=real', "OUTLOOK_CLIENT_ID=$OutlookClientId") {
                $name = $setting.Split('=')[0]
                $pattern = "(?m)^${name}=[^\r\n]*"
                if ($updated -match $pattern) {
                    $updated = [regex]::Replace($updated, $pattern, $setting)
                } else {
                    $updated = $updated.TrimEnd([char]13, [char]10) + [Environment]::NewLine + $setting + [Environment]::NewLine
                }
            }
            [IO.File]::WriteAllText($envPath, $updated)
            try {
                Invoke-Compose up -d --no-deps --no-build --wait --wait-timeout 60 portal
                Invoke-Compose exec -T portal enterprise-portal outlook-check
            } catch {
                [IO.File]::WriteAllText($envPath, $original)
                Invoke-Compose up -d --no-deps --no-build --wait --wait-timeout 60 portal
                throw
            }
            Write-Output "Abra http://localhost:$port/#/vinculos para autorizar sua conta no Outlook."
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
