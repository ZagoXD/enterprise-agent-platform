#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][Guid]$TaskId,
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$Username,
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$OutputDirectory,
    [uri]$Portal = 'http://localhost:8080'
)

$ErrorActionPreference = 'Stop'
if (-not $Portal.IsLoopback -or $Portal.Scheme -notin @('http', 'https')) {
    throw 'O publicador de demonstração usa apenas o portal local.'
}
$source = Split-Path -Parent $PSScriptRoot
$output = [IO.Path]::GetFullPath($OutputDirectory, $source)
if (Test-Path -LiteralPath $output) {
    throw "Use um diretório novo para preservar o conteúdo existente: $output"
}

function Invoke-LocalGit {
    param([string[]]$Arguments)
    & git @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Git encerrou com código $LASTEXITCODE."
    }
}

$portalUrl = $Portal.GetLeftPart([UriPartial]::Authority)
$body = @{ username = $Username; password = 'SandboxDemo!2026' } | ConvertTo-Json
$null = Invoke-RestMethod "$portalUrl/api/login" -SessionVariable portalSession -Method Post -ContentType 'application/json' -Body $body -MaximumRedirection 0
$detail = Invoke-RestMethod "$portalUrl/api/tasks/$TaskId" -WebSession $portalSession -MaximumRedirection 0
if ($detail.task.mode -ne 'mock' -or $detail.task.status -ne 'DONE') {
    throw 'Selecione uma tarefa MOCK em DONE.'
}
$artifact = Invoke-RestMethod "$portalUrl/api/tasks/$TaskId/artifact" -WebSession $portalSession -MaximumRedirection 0
$recipes = @{
    invoice_dashboard = @{ path = 'portal/src/modules/comercial/agent-feature.tsx'; template = 'skills/templates/invoice-dashboard.tsx' }
    purchase_export = @{ path = 'portal/src/modules/compras/agent-feature.json'; template = 'skills/templates/purchase-export.json' }
}
$recipe = $recipes[$detail.task.kind]
if (-not $recipe) { throw 'Extensão ausente do catálogo.' }
$expectedContent = [IO.File]::ReadAllText((Join-Path $source $recipe.template))
$checksum = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes([string]$artifact.content))).ToLowerInvariant()
if ($artifact.path -cne $recipe.path -or $artifact.content -cne $expectedContent -or $artifact.sha256 -cne $checksum) {
    throw 'O conteúdo da tarefa não corresponde ao catálogo de extensões.'
}

$null = Invoke-LocalGit -Arguments @('-C', $source, 'rev-parse', '--verify', 'HEAD')
$null = New-Item -Path $output -ItemType Directory
$origin = Join-Path $output 'origin.git'
$checkout = Join-Path $output 'portal-checkout'
$publisher = Join-Path $output 'publication-worktree'
$branch = 'mock-task-' + $TaskId.ToString('N')

Invoke-LocalGit -Arguments @('init', '--bare', '--initial-branch=main', $origin)
Invoke-LocalGit -Arguments @('--git-dir', $origin, 'config', 'core.autocrlf', 'false')
Invoke-LocalGit -Arguments @('--git-dir', $origin, 'fetch', $source, 'HEAD:refs/heads/main')
Invoke-LocalGit -Arguments @('clone', '--config', 'core.autocrlf=false', '--branch', 'main', $origin, $checkout)
Invoke-LocalGit -Arguments @('--git-dir', $origin, 'worktree', 'add', '-b', $branch, $publisher, 'main')
$manifest = [IO.Path]::GetFullPath($artifact.path, $publisher)
$null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $manifest)
[IO.File]::WriteAllText($manifest, $artifact.content)
Invoke-LocalGit -Arguments @('-C', $publisher, 'add', '--', $artifact.path)
Invoke-LocalGit -Arguments @('-C', $publisher, '-c', 'user.name=Sandbox Demo Bot', '-c', 'user.email=sandbox-demo@example.invalid', '-c', 'core.hooksPath=.git/no-hooks', 'commit', '-m', "Ativa extensão de $($detail.task.code)")
$mergeSha = Invoke-LocalGit -Arguments @('-C', $publisher, 'rev-parse', 'HEAD')
$parentSha = Invoke-LocalGit -Arguments @('-C', $publisher, 'rev-parse', 'HEAD^')
Invoke-LocalGit -Arguments @('--git-dir', $origin, 'update-ref', 'refs/heads/main', $mergeSha, $parentSha)
if (([IO.Path]::GetFullPath($publisher)) -cne (Join-Path $output 'publication-worktree') -or -not (Test-Path -LiteralPath $publisher -PathType Container)) {
    throw 'O caminho do worktree temporário não corresponde ao diretório de demonstração.'
}
Invoke-LocalGit -Arguments @('--git-dir', $origin, 'worktree', 'remove', $publisher)
Invoke-LocalGit -Arguments @('-C', $checkout, 'pull', '--ff-only', 'origin', 'main')
$appliedSha = Invoke-LocalGit -Arguments @('-C', $checkout, 'rev-parse', 'HEAD')
$installed = Join-Path $checkout $artifact.path
if ($appliedSha -cne $mergeSha -or -not (Test-Path -LiteralPath $installed -PathType Leaf) -or (Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash.ToLowerInvariant() -cne $checksum) {
    throw 'O checkout de demonstração não recebeu o artefato aprovado.'
}

[pscustomobject]@{
    checkout = $checkout
    repository = $origin
    sha = $appliedSha
    feature = $artifact.path
}
