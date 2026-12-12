# Compilação local para Windows (.exe / .msi)
$ErrorActionPreference = "Stop"
$ProjectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $ProjectRoot

Write-Host "Pasta raiz detectada: $ProjectRoot" -ForegroundColor DarkCyan
Write-Host "Compilando G Pro • Ultra para Windows..." -ForegroundColor Cyan

if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    cargo install tauri-cli --version "^2" --locked
}

cargo tauri build
Write-Host "Concluído! Instaladores em: src-tauri\target\release\bundle\" -ForegroundColor Green
