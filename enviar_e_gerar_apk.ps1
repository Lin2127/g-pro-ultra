param(
    [string]$RepoUrl = "https://github.com/Lin2127/g-pro-ultra.git",
    [string]$BaseBranch = "main",
    [string]$Branch = "android-apk"
)

$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "  G Pro • Ultra — Envio Definitivo APK Android" -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $ScriptDir

if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    Write-Host "[ERRO] Git não encontrado no PATH." -ForegroundColor Red
    exit 1
}

if (-not (Test-Path (Join-Path $ScriptDir ".git"))) {
    git init 2>&1 | Out-Null
}

$currentOrigin = ""
$remoteOut = git remote get-url origin 2>$null
if ($LASTEXITCODE -eq 0 -and $remoteOut) {
    $currentOrigin = ($remoteOut | Out-String).Trim()
}
if ([string]::IsNullOrWhiteSpace($currentOrigin)) {
    git remote add origin $RepoUrl 2>&1 | Out-Null
    $currentOrigin = $RepoUrl
}

$u = (git config user.name 2>$null | Out-String).Trim()
$e = (git config user.email 2>$null | Out-String).Trim()
if ([string]::IsNullOrWhiteSpace($u)) { git config user.name "G-Pro-Ultra" 2>&1 | Out-Null }
if ([string]::IsNullOrWhiteSpace($e)) { git config user.email "build@g-pro-ultra.local" 2>&1 | Out-Null }

Write-Host "[INFO] Atualizando referências remotas..." -ForegroundColor Cyan
git fetch origin --prune 2>&1 | Out-Null

git show-ref --verify --quiet "refs/remotes/origin/$BaseBranch" 2>$null
$hasRemoteBase = ($LASTEXITCODE -eq 0)

if ($hasRemoteBase) {
    git branch -f $BaseBranch "origin/$BaseBranch" 2>&1 | Out-Null
}

git show-ref --verify --quiet "refs/heads/$BaseBranch" 2>$null
$hasLocalBase = ($LASTEXITCODE -eq 0)

# Garante criação da branch alvo de forma explícita e verificável
git checkout -B $Branch 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) {
    Write-Host "[ERRO] Não foi possível criar/selecionar a branch '$Branch'." -ForegroundColor Red
    exit 1
}

if ($hasLocalBase) {
    $mb = (git merge-base $BaseBranch HEAD 2>$null | Out-String).Trim()
    if ([string]::IsNullOrWhiteSpace($mb)) {
        git reset --soft $BaseBranch 2>&1 | Out-Null
    } else {
        git rebase $BaseBranch 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            git rebase --abort 2>&1 | Out-Null
            git reset --soft $BaseBranch 2>&1 | Out-Null
        }
    }
}

git add -A 2>&1 | Out-Null
$pending = (git status --porcelain 2>$null | Out-String).Trim()
if (-not [string]::IsNullOrWhiteSpace($pending)) {
    git commit -m "Build Android APK Controle Remoto" 2>&1 | Out-Null
    Write-Host "[OK] Commit criado na branch '$Branch'." -ForegroundColor Green
}

# Verifica se HEAD aponta para um commit válido antes de fazer push
git rev-parse --verify --quiet HEAD 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) {
    git commit --allow-empty -m "Build Android APK Controle Remoto" 2>&1 | Out-Null
}

Write-Host "[INFO] Enviando branch '$Branch'..." -ForegroundColor Cyan
git push -u origin "HEAD:refs/heads/$Branch" --force 2>&1 | Out-Host

if ($LASTEXITCODE -ne 0) {
    Write-Host "[ERRO] Falha no git push." -ForegroundColor Red
    exit 1
}

$actionsUrl = ($currentOrigin -replace '\.git$', '') + "/actions"
Write-Host ""
Write-Host "[SUCESSO] Enviado para '$Branch'! O GitHub Actions está compilando o APK." -ForegroundColor Green
Write-Host "Abra para baixar o APK em Artifacts:" -ForegroundColor Cyan
Write-Host "  $actionsUrl" -ForegroundColor White
