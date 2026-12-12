param(
    [string]$RepoUrl = "",
    [string]$MensagemCommit = "Atualiza G Pro Ultra e dispara build macOS e Linux",
    [switch]$ForcePush
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "  G Pro • Ultra — Envio GitHub & Build macOS / Linux" -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

# Garante execução na pasta onde o script está salvo
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $ScriptDir

# 1. Verifica se o Git está instalado
if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    Write-Host "[ERRO] Git não encontrado no PATH. Instale o Git for Windows e tente novamente." -ForegroundColor Red
    exit 1
}

# 2. Inicializa o repositório Git caso a pasta extraída ainda não tenha .git
if (-not (Test-Path (Join-Path $ScriptDir ".git"))) {
    Write-Host "[INFO] Repositório Git não detectado. Inicializando..." -ForegroundColor Yellow
    git init | Out-Null
    git branch -M main
}

# 3. Verifica/configura o remote 'origin'
$currentOrigin = ""
try {
    $currentOrigin = (git remote get-url origin 2>$null).Trim()
} catch {
    $currentOrigin = ""
}

if ([string]::IsNullOrWhiteSpace($currentOrigin)) {
    if ([string]::IsNullOrWhiteSpace($RepoUrl)) {
        $RepoUrl = Read-Host "Cole a URL do seu repositório GitHub (ex: https://github.com/usuario/g-pro-ultra.git)"
    }
    if ([string]::IsNullOrWhiteSpace($RepoUrl)) {
        Write-Host "[ERRO] URL do repositório não informada. Operação cancelada." -ForegroundColor Red
        exit 1
    }
    git remote add origin $RepoUrl.Trim()
    $currentOrigin = $RepoUrl.Trim()
    Write-Host "[OK] Remote 'origin' configurado: $currentOrigin" -ForegroundColor Green
} else {
    Write-Host "[OK] Remote 'origin' atual: $currentOrigin" -ForegroundColor Green
}

# 4. Garante nome/e-mail mínimos no Git local caso nunca tenham sido configurados
$gitUser = ""
$gitEmail = ""
try { $gitUser = (git config user.name 2>$null).Trim() } catch {}
try { $gitEmail = (git config user.email 2>$null).Trim() } catch {}

if ([string]::IsNullOrWhiteSpace($gitUser)) {
    git config user.name "G-Pro-Ultra"
}
if ([string]::IsNullOrWhiteSpace($gitEmail)) {
    git config user.email "build@g-pro-ultra.local"
}

# 5. Adiciona arquivos e faz commit se houver alterações
Write-Host "[INFO] Preparando arquivos para envio..." -ForegroundColor Cyan
git add -A

$pending = git status --porcelain
if (-not [string]::IsNullOrWhiteSpace($pending)) {
    git commit -m $MensagemCommit
    Write-Host "[OK] Commit criado com sucesso." -ForegroundColor Green
} else {
    Write-Host "[INFO] Nenhuma alteração nova para commitar. Prosseguindo com o push..." -ForegroundColor Yellow
}

# 6. Envia para a branch main (tenta push normal; se falhar por histórico divergente após git init, usa --force)
Write-Host "[INFO] Enviando para GitHub (branch main)..." -ForegroundColor Cyan
git branch -M main

if ($ForcePush) {
    git push -u origin main --force
} else {
    git push -u origin main
    if ($LASTEXITCODE -ne 0) {
        Write-Host "[AVISO] Histórico local divergente (pasta recém-extraída). Reenviando com --force..." -ForegroundColor Yellow
        git push -u origin main --force
    }
}

if ($LASTEXITCODE -ne 0) {
    Write-Host "[ERRO] Falha ao enviar para o GitHub. Verifique suas credenciais ou a URL do repositório." -ForegroundColor Red
    exit 1
}

$actionsUrl = ($currentOrigin -replace '\.git$', '') + "/actions"
Write-Host ""
Write-Host "[SUCESSO] Código enviado! O GitHub Actions já iniciou a compilação." -ForegroundColor Green
Write-Host "Acompanhe e baixe o .dmg (macOS) e .AppImage/.deb (Linux) em:" -ForegroundColor Cyan
Write-Host "  $actionsUrl" -ForegroundColor White
