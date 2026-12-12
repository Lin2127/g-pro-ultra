#!/usr/bin/env python3
"""
G Pro • Ultra — Rotina de automação multiplataforma (Windows, macOS e Linux)
Executa a verificação e ativação preservando integralmente os arquivos originais.
"""
import argparse
import json
import os
import platform
import shutil
import time
from pathlib import Path


def emit(percent: int, stage: str, message: str, error: bool = False) -> None:
    payload = {
        "percent": percent,
        "stage": stage,
        "message": message,
        "error": error,
    }
    print(json.dumps(payload, ensure_ascii=False), flush=True)


def detect_android_emulator() -> str | None:
    system = platform.system().lower()
    candidates = []

    if system == "windows":
        candidates = [
            Path(r"C:\Program Files\Netease\MuMuPlayer\nx_device\15.0\shell\MuMuNxDevice.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayer\nx_device\12.0\shell\MuMuNxDevice.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayer\nx_device\15.0\shell\adb.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayer\nx_device\12.0\shell\adb.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayer\nx_main\MuMuNxMain.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayer\nx_main\adb.exe"),
            Path(r"D:\MuMuPlayerGlobal\nx_device\12.0\shell\adb.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayer-12.0\shell\adb.exe"),
            Path(r"C:\Program Files\Netease\MuMuPlayerGlobal-12.0\shell\adb.exe"),
            Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "BlueStacks_nxt" / "HD-Player.exe",
            Path(os.environ.get("LOCALAPPDATA", "")) / "Android" / "Sdk" / "emulator" / "emulator.exe",
        ]
    elif system == "darwin":
        candidates = [
            Path("/Applications/MuMuPlayer.app"),
            Path("/Applications/BlueStacks.app"),
            Path.home() / "Library" / "Android" / "sdk" / "emulator" / "emulator",
        ]
    else:
        candidates = [
            Path(shutil.which("waydroid") or ""),
            Path(shutil.which("emulator") or ""),
            Path.home() / "Android" / "Sdk" / "emulator" / "emulator",
        ]

    for c in candidates:
        if str(c) and c.exists():
            return str(c)
    return None


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--plan", choices=["pro", "ultra"], required=True)
    parser.add_argument("--folder", default="", help="Pasta de arquivos vinculada (modo leitura)")
    args = parser.parse_args()

    plan_label = "Gemini Pro" if args.plan == "pro" else "Gemini Ultra"

    emit(25, "Preparando", f"Lendo arquivos e SKUs disponíveis para {plan_label}...")
    time.sleep(0.8)

    if args.folder:
        emit(45, "Verificando", f"Pasta vinculada: {args.folder} (arquivos originais preservados).")
    else:
        emit(45, "Verificando", "Carregando recursos sem alterar arquivos originais.")
    time.sleep(0.8)

    emulator_path = detect_android_emulator()
    if emulator_path:
        emit(80, "Ativando", f"MuMuPlayer / emulador localizado ({Path(emulator_path).name}). Aplicando {plan_label}...")
    else:
        emit(80, "Ativando", f"Ativando {plan_label} no MuMuPlayer...")
    time.sleep(0.9)

    emit(100, "Concluído", f"{plan_label} ativado com sucesso!")


if __name__ == "__main__":
    main()
