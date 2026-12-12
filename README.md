# G Pro • Ultra — Programa Multiplataforma (Windows, macOS e Linux)

Projeto desktop completo estruturado em **Tauri v2 (Rust)** + **Interface HTML5/CSS/JS** (com ondas pulsantes e energia percorrendo a malha do fundo) + **Automação Python**.

## Estrutura do Pacote
- `ui/index.html` — Interface visual completa (também pode ser aberta direto no navegador como prévia).
- `src-tauri/` — Núcleo nativo em Rust (controles da janela sem borda e execução segura da rotina).
- `automation/installer.py` — Script multiplataforma de verificação, detecção de emulador Android e ativação dos planos Pro e Ultra.
- `.github/workflows/build-release.yml` — Compilação automática na nuvem para gerar **Windows (.exe/.msi)**, **macOS (.dmg)** e **Linux (.AppImage/.deb)** simultaneamente.
- `scripts/` — Scripts prontos para compilação local em cada sistema.

## Como gerar os 3 instaladores automaticamente (sem precisar de Mac ou Linux)
1. Crie um repositório no GitHub e envie todos os arquivos deste ZIP.
2. Acesse a aba **Ações (Actions)** do repositório.
3. Clique em **Compilação Multiplataforma (Windows, macOS e Linux)** → **Executar fluxo (Run workflow)**.
4. Ao finalizar, baixe os instaladores prontos na seção **Artefatos (Artifacts)**:
   - `G-Pro-Ultra-windows-latest` (`.exe` / `.msi`)
   - `G-Pro-Ultra-macos-latest` (`.dmg`)
   - `G-Pro-Ultra-ubuntu-22.04` (`.AppImage` / `.deb`)

## Compilação Local (Windows PowerShell)
Execute na pasta raiz do projeto:
```powershell
.\scripts\build_windows.ps1
```
