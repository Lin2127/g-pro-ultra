#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;


/// Formata timestamp UTC (YYYY-MM-DD HH:MM:SS) sem dependências externas
fn current_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;

    // Conversão civil a partir de dias desde 1970-01-01
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", year, m, d, hh, mm, ss)
}

/// Resolve o caminho do arquivo g-pro-ultra.log (ao lado do executável; fallback para AppData/Temp se sem permissão)
fn resolve_log_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("g-pro-ultra.log");
            if OpenOptions::new().create(true).append(true).open(&candidate).is_ok() {
                return candidate;
            }
        }
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local_app_data).join("G Pro Ultra");
        let _ = fs::create_dir_all(&dir);
        let candidate = dir.join("g-pro-ultra.log");
        if OpenOptions::new().create(true).append(true).open(&candidate).is_ok() {
            return candidate;
        }
    }
    std::env::temp_dir().join("g-pro-ultra.log")
}

fn append_log(level: &str, message: &str) {
    let path = resolve_log_path();
    let ts = current_timestamp();
    let clean_msg = message.replace('\r', "").trim().to_string();
    if clean_msg.is_empty() {
        return;
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{}] [{}] {}", ts, level.to_uppercase(), clean_msg);
    }
}

#[tauri::command]
fn write_log(level: String, message: String) {
    append_log(&level, &message);
}

#[tauri::command]
fn get_log_path() -> String {
    resolve_log_path().to_string_lossy().to_string()
}

#[tauri::command]
fn open_log_file() -> Result<String, String> {
    let path = resolve_log_path();
    if !path.exists() {
        append_log("INFO", "Arquivo de log criado.");
    }
    let path_str = path.to_string_lossy().to_string();
    let res = if cfg!(target_os = "windows") {
        new_bg_cmd("cmd")
            .args(["/C", "start", "", &path_str])
            .spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(&path_str).spawn()
    } else {
        Command::new("xdg-open").arg(&path_str).spawn()
    };

    res.map(|_| path_str)
        .map_err(|e| format!("Falha ao abrir g-pro-ultra.log: {}", e))
}

fn new_bg_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

struct ActiveProcessState {
    stdin: Mutex<Option<ChildStdin>>,
    pid: Mutex<Option<u32>>,
    cancelled: Arc<AtomicBool>,
}

#[derive(Clone, Serialize)]
struct ProgressPayload {
    percent: u8,
    stage: String,
    message: String,
    error: bool,
}

#[derive(Clone, Serialize)]
struct FolderSelection {
    path: String,
    name: String,
    file_count: usize,
    entry_script: String,
    detected_scripts: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
struct MumuVmInfo {
    index: String,
    name: String,
    is_started: bool,
    adb_port: Option<u16>,
    android_ver: Option<String>,
}

#[derive(Clone, Serialize)]
struct EnvStatus {
    python_ok: bool,
    python_version: String,
    frida_ok: bool,
    frida_version: String,
    adb_ok: bool,
    adb_status: String,
    mumu_open: bool,
    mumu_android: String,
    mumu_exe_path: String,
    mumu_instances: Vec<MumuVmInfo>,
}

fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let out = new_bg_cmd(program).args(args).output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        if !stdout.is_empty() {
            Some(stdout)
        } else if !stderr.is_empty() {
            Some(stderr)
        } else {
            Some(String::new())
        }
    } else {
        None
    }
}

fn detect_python() -> (bool, String, &'static str) {
    let candidates: &[&str] = if cfg!(target_os = "windows") {
        &["python", "python3", "py"]
    } else {
        &["python3", "python"]
    };

    for &cmd in candidates {
        if let Some(out) = run_capture(cmd, &["--version"]) {
            let clean = out.lines().next().unwrap_or("").trim().to_string();
            if clean.to_lowercase().contains("python") {
                let ver = clean
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or(&clean)
                    .to_string();
                return (true, ver, cmd);
            }
        }
    }
    (false, "Não encontrado".to_string(), "python")
}

fn detect_frida(python_cmd: &str) -> (bool, String) {
    if let Some(out) = run_capture("frida", &["--version"]) {
        let ver = out.lines().next().unwrap_or("").trim().to_string();
        if !ver.is_empty() {
            return (true, ver);
        }
    }
    if let Some(out) = run_capture(python_cmd, &["-c", "import frida; print(frida.__version__)"]) {
        let ver = out.lines().next().unwrap_or("").trim().to_string();
        if !ver.is_empty() {
            return (true, ver);
        }
    }
    (false, "Não instalado".to_string())
}

/// Localiza o MuMuManager.exe (gerenciador oficial de instâncias do MuMuPlayer NX/12/15)
fn find_mumu_manager() -> Option<String> {
    if !cfg!(target_os = "windows") {
        return None;
    }
    let candidates = [
        r"C:\Program Files\Netease\MuMuPlayer\nx_main\MuMuManager.exe",
        r"C:\Program Files\Netease\MuMuPlayer\shell\MuMuManager.exe",
        r"C:\Program Files\Netease\MuMuPlayer\nx_device\12.0\shell\MuMuManager.exe",
        r"C:\Program Files\Netease\MuMuPlayer\nx_device\15.0\shell\MuMuManager.exe",
        r"D:\MuMuPlayerGlobal\nx_main\MuMuManager.exe",
        r"C:\Program Files\Netease\MuMuPlayer-12.0\shell\MuMuManager.exe",
    ];
    for p in candidates {
        if Path::new(p).exists() {
            return Some(p.to_string());
        }
    }
    None
}

/// Consulta via MuMuManager.exe TODAS as instâncias reais criadas pelo usuário
fn query_mumu_manager_vms() -> Vec<MumuVmInfo> {
    let mgr = match find_mumu_manager() {
        Some(m) => m,
        None => return Vec::new(),
    };
    let out = match run_capture(&mgr, &["info", "-v", "all"]) {
        Some(o) => o,
        None => return Vec::new(),
    };
    let parsed: serde_json::Value = match serde_json::from_str(&out) {
        Ok(p) => p,
        Err(_) => return Vec::new(),
    };

    let mut vms: Vec<MumuVmInfo> = Vec::new();
    let parse_obj = |idx_fallback: &str, obj: &serde_json::Value| -> Option<MumuVmInfo> {
        if !obj.is_object() {
            return None;
        }
        let index = obj["index"]
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| obj["index"].as_u64().map(|n| n.to_string()))
            .unwrap_or_else(|| idx_fallback.to_string());
        let name = obj["name"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Android Device-{}", index));
        let is_started = obj["is_process_started"].as_bool().unwrap_or(false)
            || obj["is_android_started"].as_bool().unwrap_or(false);
        let adb_port = obj["adb_port"].as_u64().map(|p| p as u16);

        let android_ver = obj["android_version"]
            .as_str()
            .or_else(|| obj["os_version"].as_str())
            .or_else(|| obj["version"].as_str())
            .map(|s| {
                let major = s.split('.').next().unwrap_or(s).trim();
                format!("Android {}", major)
            });

        Some(MumuVmInfo {
            index,
            name,
            is_started,
            adb_port,
            android_ver,
        })
    };

    if parsed.get("index").is_some() || parsed.get("is_process_started").is_some() {
        if let Some(vm) = parse_obj("0", &parsed) {
            vms.push(vm);
        }
    } else if let Some(map) = parsed.as_object() {
        for (k, v) in map {
            if let Some(vm) = parse_obj(k, v) {
                vms.push(vm);
            }
        }
    }

    vms.sort_by_key(|v| v.index.parse::<u32>().unwrap_or(999));
    vms
}

fn pick_primary_vm(vms: &[MumuVmInfo]) -> Option<MumuVmInfo> {
    vms.iter()
        .find(|v| v.is_started)
        .cloned()
        .or_else(|| vms.first().cloned())
}

/// Verifica as pastas de VMs reais criadas pelo usuário (ex: vms\MuMuPlayer-12.0-0) para saber qual Android existe de fato
fn detect_configured_vm_android() -> Option<String> {
    if !cfg!(target_os = "windows") {
        return None;
    }
    let vm_dirs = [
        r"C:\Program Files\Netease\MuMuPlayer\vms",
        r"D:\MuMuPlayerGlobal\vms",
        r"C:\Program Files\Netease\MuMuPlayerGlobal\vms",
    ];
    for dir in vm_dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.contains("12.0") {
                    return Some("Android 12".to_string());
                }
                if name.contains("15.0") {
                    return Some("Android 15".to_string());
                }
            }
        }
    }
    None
}

/// Obtém o caminho REAL do processo MuMuNxDevice.exe em execução no Windows (rápido: testa tasklist primeiro)
fn get_running_mumu_exe_path() -> Option<String> {
    if cfg!(target_os = "windows") {
        let running = run_capture("tasklist", &["/FI", "IMAGENAME eq MuMuNxDevice.exe", "/NH"])
            .map(|o| o.to_lowercase().contains("mumunxdevice.exe"))
            .unwrap_or(false);
        if !running {
            return None;
        }
        // Só consulta o caminho completo se o processo realmente estiver ativo
        let ps_script = "Get-CimInstance Win32_Process -Filter \"Name='MuMuNxDevice.exe'\" | Select-Object -First 1 -ExpandProperty ExecutablePath";
        if let Some(out) = run_capture("powershell", &["-NoProfile", "-Command", ps_script]) {
            let trimmed = out.lines().next().unwrap_or("").trim().to_string();
            if !trimmed.is_empty() && trimmed.to_lowercase().contains("mumunxdevice.exe") {
                return Some(trimmed);
            }
        }
        Some("MuMuNxDevice.exe".to_string())
    } else {
        if let Some(out) = run_capture("ps", &["-A", "-o", "comm="]) {
            let lower = out.to_lowercase();
            if lower.contains("mumu") || lower.contains("nemu") {
                return Some("MuMuPlayer".to_string());
            }
        }
        None
    }
}

fn find_adb_binary(running_exe: Option<&str>) -> String {
    if let Some(exe_path) = running_exe {
        if let Some(parent) = Path::new(exe_path).parent() {
            let sibling_adb = parent.join("adb.exe");
            if sibling_adb.exists() {
                return sibling_adb.to_string_lossy().to_string();
            }
        }
    }
    if run_capture("adb", &["version"]).is_some() {
        return "adb".to_string();
    }
    if cfg!(target_os = "windows") {
        let mumu_paths = [
            r"C:\Program Files\Netease\MuMuPlayer\nx_main\adb.exe",
            r"C:\Program Files\Netease\MuMuPlayer\nx_device\12.0\shell\adb.exe",
            r"C:\Program Files\Netease\MuMuPlayer\nx_device\15.0\shell\adb.exe",
            r"D:\MuMuPlayerGlobal\nx_device\12.0\shell\adb.exe",
        ];
        for p in mumu_paths {
            if Path::new(p).exists() {
                return p.to_string();
            }
        }
    }
    "adb".to_string()
}

/// Conecta automaticamente na porta ADB do MuMuPlayer e lê a versão REAL do Android (ro.build.version.release)
fn detect_adb_and_real_android(running_exe: Option<&str>, adb_port: Option<u16>) -> (bool, String, Option<String>) {
    let adb_bin = find_adb_binary(running_exe);

    // Se o emulador está aberto, garante conexão na porta ADB (porta do MuMuManager ou padrão 16384)
    if running_exe.is_some() {
        let port = adb_port.unwrap_or(16384);
        let target = format!("127.0.0.1:{}", port);
        let _ = run_capture(&adb_bin, &["connect", &target]);
    }

    if let Some(out) = run_capture(&adb_bin, &["devices"]) {
        let devices: Vec<&str> = out
            .lines()
            .skip(1)
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && l.ends_with("device"))
            .collect();

        if !devices.is_empty() {
            let serial = devices[0].split_whitespace().next().unwrap_or("");
            let release = if !serial.is_empty() {
                run_capture(&adb_bin, &["-s", serial, "shell", "getprop", "ro.build.version.release"])
            } else {
                run_capture(&adb_bin, &["shell", "getprop", "ro.build.version.release"])
            };
            let clean_ver = release
                .map(|v| v.lines().next().unwrap_or("").trim().to_string())
                .filter(|v| !v.is_empty());

            return (true, format!("Ativo ({})", devices.len()), clean_ver);
        }
        return (true, "Ativo".to_string(), None);
    }
    (false, "Inativo".to_string(), None)
}

fn infer_android_from_exe_path(exe_path: &str) -> Option<String> {
    let lower = exe_path.to_lowercase();
    if lower.contains(r"\nx_device\12.0\") || lower.contains("/nx_device/12.0/") {
        return Some("Android 12".to_string());
    }
    if lower.contains(r"\nx_device\15.0\") || lower.contains("/nx_device/15.0/") {
        return Some("Android 15".to_string());
    }
    if let Some(idx) = lower.find("nx_device") {
        let rest = &exe_path[idx + "nx_device".len()..];
        let trimmed = rest.trim_start_matches(|c| c == '\\' || c == '/');
        if let Some(ver_folder) = trimmed.split(|c| c == '\\' || c == '/').next() {
            if !ver_folder.is_empty() {
                let major = ver_folder.split('.').next().unwrap_or(ver_folder);
                return Some(format!("Android {}", major));
            }
        }
    }
    None
}

fn launch_mumu_sync(vm_index: Option<String>) -> Result<String, String> {
    if cfg!(target_os = "windows") {
        // 1º: Usa o MuMuManager.exe para ligar exatamente a instância escolhida pelo usuário (ou a padrão)
        if let Some(mgr) = find_mumu_manager() {
            let target_idx = vm_index
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let vms = query_mumu_manager_vms();
                    pick_primary_vm(&vms).map(|v| v.index)
                })
                .unwrap_or_else(|| "0".to_string());

            if new_bg_cmd(&mgr)
                .args(["control", "-v", &target_idx, "launch"])
                .spawn()
                .is_ok()
            {
                let msg = "Instância do MuMuPlayer iniciada.".to_string();
                append_log("MUMU", &msg);
                return Ok(msg);
            }
        }

        // 2º: Se não houver MuMuManager, escolhe o MuMuNxDevice.exe da versão realmente configurada nas VMs
        let preferred_ver = detect_configured_vm_android();
        let p12 = r"C:\Program Files\Netease\MuMuPlayer\nx_device\12.0\shell\MuMuNxDevice.exe";
        let p15 = r"C:\Program Files\Netease\MuMuPlayer\nx_device\15.0\shell\MuMuNxDevice.exe";

        let ordered = if preferred_ver.as_deref() == Some("Android 15") {
            [("Android 15", p15), ("Android 12", p12)]
        } else {
            [("Android 12", p12), ("Android 15", p15)]
        };

        for (ver, path) in ordered {
            if Path::new(path).exists() {
                return Command::new(path)
                    .spawn()
                    .map(|_| format!("{} iniciado.", ver))
                    .map_err(|e| format!("Falha ao iniciar {}: {}", path, e));
            }
        }

        let fallback = r"C:\Program Files\Netease\MuMuPlayer\nx_main\MuMuNxMain.exe";
        if Path::new(fallback).exists() {
            return Command::new(fallback)
                .spawn()
                .map(|_| "MuMuPlayer iniciado.".to_string())
                .map_err(|e| format!("Falha ao iniciar MuMuPlayer: {}", e));
        }
        Err("MuMuNxDevice.exe não encontrado nas pastas 12.0 ou 15.0.".to_string())
    } else if cfg!(target_os = "macos") {
        if Path::new("/Applications/MuMuPlayer.app").exists() {
            Command::new("open")
                .args(["-a", "MuMuPlayer"])
                .spawn()
                .map(|_| "MuMuPlayer iniciado no macOS.".to_string())
                .map_err(|e| format!("Falha ao iniciar MuMuPlayer: {}", e))
        } else {
            Err("MuMuPlayer.app não encontrado em /Applications.".to_string())
        }
    } else {
        Err("Inicialização automática do MuMuPlayer disponível apenas no Windows e macOS.".to_string())
    }
}

#[tauri::command]
async fn launch_mumu(vm_index: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || launch_mumu_sync(vm_index))
        .await
        .map_err(|e| format!("Erro interno ao iniciar MuMuPlayer: {}", e))?
}


fn shutdown_mumu_sync(vm_index: Option<String>) -> Result<String, String> {
    if cfg!(target_os = "windows") {
        if let Some(mgr) = find_mumu_manager() {
            let target_idx = vm_index
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let vms = query_mumu_manager_vms();
                    pick_primary_vm(&vms).map(|v| v.index)
                })
                .unwrap_or_else(|| "0".to_string());

            if new_bg_cmd(&mgr)
                .args(["control", "-v", &target_idx, "shutdown"])
                .spawn()
                .is_ok()
            {
                let msg = "Instância do MuMuPlayer desligada.".to_string();
                append_log("MUMU", &msg);
                return Ok(msg);
            }
        }

        // Fallback: encerra o processo MuMuNxDevice.exe
        if let Ok(out) = new_bg_cmd("taskkill")
            .args(["/F", "/IM", "MuMuNxDevice.exe"])
            .output()
        {
            if out.status.success() {
                let msg = "Instância do MuMuPlayer encerrada.".to_string();
                append_log("MUMU", &msg);
                return Ok(msg);
            }
        }
        Err("Não foi possível desligar a instância ativa.".to_string())
    } else if cfg!(target_os = "macos") {
        let res = new_bg_cmd("osascript")
            .args(["-e", "quit app \"MuMuPlayer\""])
            .output();
        match res {
            Ok(out) if out.status.success() => {
                let msg = "MuMuPlayer desligado no macOS.".to_string();
                append_log("MUMU", &msg);
                Ok(msg)
            }
            _ => Err("Falha ao desligar o MuMuPlayer no macOS.".to_string()),
        }
    } else {
        Err("Desligamento automático disponível apenas no Windows e macOS.".to_string())
    }
}

#[tauri::command]
async fn shutdown_mumu(vm_index: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || shutdown_mumu_sync(vm_index))
        .await
        .map_err(|e| format!("Erro interno ao desligar MuMuPlayer: {}", e))?
}

fn check_environment_sync() -> EnvStatus {
    let (python_ok, python_version, py_cmd) = detect_python();
    let (frida_ok, frida_version) = detect_frida(py_cmd);
    let mumu_instances = query_mumu_manager_vms();
    let vm_info = pick_primary_vm(&mumu_instances);
    let running_exe = get_running_mumu_exe_path();
    let mumu_open = running_exe.is_some() || vm_info.as_ref().map(|v| v.is_started).unwrap_or(false);

    let adb_port = vm_info.as_ref().and_then(|v| v.adb_port);
    let (adb_ok, adb_status, adb_android_ver) = detect_adb_and_real_android(running_exe.as_deref(), adb_port);

    // Ordem real de detecção do Android:
    // 1º: ro.build.version.release lido diretamente via ADB do Android em execução
    // 2º: Caminho real do processo MuMuNxDevice.exe em execução (\12.0\ ou \15.0\)
    // 3º: Versão informada pelo MuMuManager ou pasta da VM criada em vms\
    let mumu_android = if let Some(real_ver) = adb_android_ver {
        format!("Android {}", real_ver)
    } else if let Some(ref exe) = running_exe {
        infer_android_from_exe_path(exe)
            .or_else(|| vm_info.as_ref().and_then(|v| v.android_ver.clone()))
            .or_else(detect_configured_vm_android)
            .unwrap_or_else(|| "Detectando Android...".to_string())
    } else {
        vm_info
            .as_ref()
            .and_then(|v| v.android_ver.clone())
            .or_else(detect_configured_vm_android)
            .unwrap_or_default()
    };

    EnvStatus {
        python_ok,
        python_version,
        frida_ok,
        frida_version,
        adb_ok,
        adb_status,
        mumu_open,
        mumu_android,
        mumu_exe_path: running_exe.unwrap_or_default(),
        mumu_instances,
    }
}

#[tauri::command]
async fn check_environment() -> Result<EnvStatus, String> {
    tauri::async_runtime::spawn_blocking(check_environment_sync)
        .await
        .map_err(|e| format!("Erro ao verificar ambiente: {}", e))
}

#[tauri::command]
fn window_control(window: WebviewWindow, action: String) {
    match action.as_str() {
        "minimize" => {
            let _ = window.minimize();
        }
        "maximize" => {
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
        }
        "close" => {
            let _ = window.close();
        }
        _ => {}
    }
}

#[tauri::command]
async fn run_terminal_command(command: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        append_log("CMD", &format!("Executando comando: {}", command));
        let output = if cfg!(target_os = "windows") {
            new_bg_cmd("powershell")
                .args(["-NoProfile", "-Command", &command])
                .output()
        } else {
            new_bg_cmd("sh")
                .args(["-c", &command])
                .output()
        };

        match output {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                if stderr.trim().is_empty() {
                    Ok(stdout)
                } else {
                    Ok(format!("{}{}", stdout, stderr))
                }
            }
            Err(e) => Err(format!("Falha ao executar comando: {}", e)),
        }
    })
    .await
    .map_err(|e| format!("Erro interno ao executar comando: {}", e))?
}

fn find_python() -> &'static str {
    if cfg!(target_os = "windows") {
        "python"
    } else {
        "python3"
    }
}

fn is_ignored_script(name_lower: &str) -> bool {
    if name_lower.starts_with("__") || name_lower.starts_with("_env") {
        return true;
    }
    let ignored_exact = [
        "app.py", "wizard.py", "gui.py", "ui_main.py",
        "iniciar_automacao.py", "iniciar_automacao.bat", "iniciar_automacao.ps1",
        "start.py", "start.bat", "start.ps1",
    ];
    if ignored_exact.contains(&name_lower) {
        return true;
    }
    name_lower.starts_with("geminipro_") || name_lower.starts_with("gemini_pro")
}

fn score_script_for_plan(name_lower: &str, plan: &str) -> i32 {
    let mut score = 0;
    let is_ultra_name = name_lower.contains("ultra") || name_lower.contains("multiline");
    let is_pro_name = name_lower.contains("pro") || name_lower.contains("trial");

    if plan == "ultra" {
        if is_ultra_name {
            score += 120;
        } else if is_pro_name {
            score -= 10;
        }
        if name_lower == "ultra.py" || name_lower == "multiline_ultra.py" {
            score += 50;
        }
    } else {
        if is_pro_name && !is_ultra_name {
            score += 120;
        } else if is_pro_name {
            score += 60;
        } else if is_ultra_name {
            score -= 10;
        }
        if name_lower == "pro.py" || name_lower == "pro_trials.py" {
            score += 50;
        }
    }

    if name_lower.contains("activate") || name_lower.contains("main") || name_lower.contains("run") {
        score += 20;
    }
    score
}

/// Varre recursivamente uma pasta em busca de scripts .py / .bat de ativação e arquivos de suporte
fn scan_folder_for_scripts(folder: &Path, plan: &str) -> (usize, Vec<String>, Option<PathBuf>) {
    let mut total_items: usize = 0;
    let mut detected_files: Vec<String> = Vec::new();
    let mut candidates: Vec<(i32, PathBuf)> = Vec::new();

    let mut stack: Vec<(PathBuf, usize)> = vec![(folder.to_path_buf(), 0)];
    while let Some((cur_dir, depth)) = stack.pop() {
        if depth > 5 {
            continue;
        }
        if let Ok(rd) = fs::read_dir(&cur_dir) {
            for entry in rd.flatten() {
                total_items += 1;
                let path = entry.path();
                let p_str = path.to_string_lossy().to_lowercase();
                if p_str.contains("__pycache__") || p_str.contains("\\.git\\") || p_str.contains("/.git/") {
                    continue;
                }
                if path.is_dir() {
                    stack.push((path, depth + 1));
                } else if path.is_file() {
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();
                    let lower = fname.to_lowercase();
                    let is_py = lower.ends_with(".py");
                    let is_bat = lower.ends_with(".bat");

                    if (is_py || is_bat) && !is_ignored_script(&lower) {
                        if !detected_files.contains(&fname) {
                            detected_files.push(fname.clone());
                        }
                        let mut sc = score_script_for_plan(&lower, plan);
                        if is_py {
                            sc += 15;
                        }
                        candidates.push((sc, path));
                    } else if lower.ends_with(".apk") || lower == "requirements.txt" || lower == "accounts.txt" {
                        if !detected_files.contains(&fname) {
                            detected_files.push(fname);
                        }
                    }
                }
            }
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let best = candidates.into_iter().next().map(|(_, p)| p);
    (total_items, detected_files, best)
}

fn find_entry_script_in_folder(folder: &Path, plan: &str) -> Option<PathBuf> {
    scan_folder_for_scripts(folder, plan).2
}

/// Extrai um arquivo .zip selecionado para uma subpasta local e retorna o diretório extraído
fn extract_zip_to_workdir(zip_path: &Path) -> Result<PathBuf, String> {
    let stem = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("pacote_zip");
    let safe_stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();

    let base_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir)
        .join("extracted_plans")
        .join(&safe_stem);

    if base_dir.exists() {
        let _ = fs::remove_dir_all(&base_dir);
    }
    fs::create_dir_all(&base_dir).map_err(|e| format!("Falha ao criar pasta para extração: {}", e))?;

    if cfg!(target_os = "windows") {
        let ps = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            zip_path.to_string_lossy().replace('\'', "''"),
            base_dir.to_string_lossy().replace('\'', "''")
        );
        run_capture("powershell", &["-NoProfile", "-Command", &ps])
            .ok_or_else(|| "Falha ao extrair arquivo .zip no Windows.".to_string())?;
    } else {
        let out = new_bg_cmd("unzip")
            .args(["-o", &zip_path.to_string_lossy(), "-d", &base_dir.to_string_lossy()])
            .output()
            .map_err(|e| format!("Falha ao executar unzip: {}", e))?;
        if !out.status.success() {
            return Err("Falha ao extrair arquivo .zip.".to_string());
        }
    }

    if let Ok(entries) = fs::read_dir(&base_dir) {
        let dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        if dirs.len() == 1 {
            return Ok(dirs[0].clone());
        }
    }

    Ok(base_dir)
}

/// Resolve um caminho retornado pelo diálogo mesmo quando caracteres não-ASCII viraram '?' no console legado
fn resolve_picked_path(raw_str: &str) -> Option<PathBuf> {
    let pb = PathBuf::from(raw_str);
    if pb.exists() {
        return Some(pb);
    }

    // Se o caminho contém '?', tenta casar na pasta pai por prefixo/sufixo ASCII ao redor de '?'
    let parent = pb.parent()?;
    if !parent.exists() || !parent.is_dir() {
        return None;
    }
    let target_name = pb.file_name()?.to_string_lossy().to_string();
    if !target_name.contains('?') {
        return None;
    }

    let parts: Vec<&str> = target_name
        .split('?')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    if let Ok(rd) = fs::read_dir(parent) {
        for entry in rd.flatten() {
            let cand_name = entry.file_name().to_string_lossy().to_string();
            let matches_all = parts.iter().all(|part| cand_name.contains(part));
            if !parts.is_empty() && matches_all {
                return Some(entry.path());
            }
        }
    }

    None
}

#[tauri::command]
async fn select_folder(plan: String) -> Result<Option<FolderSelection>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let picked_raw: Option<String> = if cfg!(target_os = "windows") {
            let ps = concat!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
                "$OutputEncoding = [System.Text.Encoding]::UTF8; ",
                "Add-Type -AssemblyName System.Windows.Forms; ",
                "$fb = New-Object System.Windows.Forms.FolderBrowserDialog; ",
                "$fb.Description = 'Selecione a pasta extraida do plano (ou clique Cancelar para escolher um .zip)'; ",
                "$fb.ShowNewFolderButton = $false; ",
                "if ($fb.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK -and -not [string]::IsNullOrWhiteSpace($fb.SelectedPath)) { ",
                "  Write-Output $fb.SelectedPath; ",
                "} else { ",
                "  $of = New-Object System.Windows.Forms.OpenFileDialog; ",
                "  $of.Title = 'Ou selecione um arquivo .zip do plano'; ",
                "  $of.Filter = 'Arquivo ZIP (*.zip)|*.zip|Todos os arquivos (*.*)|*.*'; ",
                "  if ($of.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK -and -not [string]::IsNullOrWhiteSpace($of.FileName)) { ",
                "    Write-Output $of.FileName; ",
                "  } ",
                "}"
            );
            run_capture("powershell", &["-NoProfile", "-STA", "-Command", ps])
                .map(|s| {
                    s.lines()
                        .map(|l| l.trim())
                        .find(|l| !l.is_empty() && !l.contains("UseDescriptionForTitle"))
                        .unwrap_or("")
                        .to_string()
                })
                .filter(|s| !s.is_empty())
        } else if cfg!(target_os = "macos") {
            run_capture(
                "osascript",
                &["-e", "POSIX path of (choose file or folder with prompt \"Selecione a pasta extraída ou arquivo .zip\")"],
            )
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        } else {
            run_capture("zenity", &["--file-selection", "--title=Selecione a pasta ou arquivo .zip"])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };

        let Some(raw_str) = picked_raw else {
            return Ok(None);
        };

        let Some(raw_path) = resolve_picked_path(&raw_str) else {
            append_log("AVISO", &format!("Caminho retornado não encontrado diretamente: {}", raw_str));
            return Err("Caminho selecionado não encontrado.".to_string());
        };

        let is_zip_file = raw_path.is_file()
            && raw_path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("zip"))
                .unwrap_or(false);

        let target_dir: PathBuf = if is_zip_file {
            append_log("ZIP", &format!("Extraindo pacote selecionado: {}", raw_path.display()));
            extract_zip_to_workdir(&raw_path)?
        } else if raw_path.is_dir() {
            raw_path.clone()
        } else if let Some(parent) = raw_path.parent() {
            if parent.is_dir() {
                parent.to_path_buf()
            } else {
                return Err("Caminho selecionado não encontrado.".to_string());
            }
        } else {
            return Err("Caminho selecionado não encontrado.".to_string());
        };

        let display_name = if is_zip_file {
            raw_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("pacote.zip")
                .to_string()
        } else {
            target_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&raw_str)
                .to_string()
        };

        let (file_count, detected_files, best_script) = scan_folder_for_scripts(&target_dir, &plan);
        let entry_script = best_script
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();

        append_log(
            "PASTA",
            &format!(
                "Origem vinculada ao plano {}: {} ({} itens, arquivos detectados: [{}], script principal: {})",
                plan.to_uppercase(),
                target_dir.display(),
                file_count,
                detected_files.join(", "),
                if entry_script.is_empty() { "nenhum .py" } else { &entry_script }
            ),
        );

        Ok(Some(FolderSelection {
            path: target_dir.to_string_lossy().to_string(),
            name: display_name,
            file_count,
            entry_script,
            detected_scripts: detected_files,
        }))
    })
    .await
    .map_err(|e| format!("Erro ao abrir seletor de pasta/zip: {}", e))?
}

#[tauri::command]
fn send_process_input(state: tauri::State<'_, ActiveProcessState>, input: String) -> Result<bool, String> {
    let mut guard = state
        .stdin
        .lock()
        .map_err(|_| "Falha ao acessar entrada do processo.".to_string())?;
    if let Some(ref mut stdin) = *guard {
        writeln!(stdin, "{}", input).map_err(|e| format!("Erro ao enviar entrada: {}", e))?;
        let _ = stdin.flush();
        append_log("INPUT", &format!("Enviado ao processo: {}", input));
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
async fn stop_installation(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ActiveProcessState>();
        state.cancelled.store(true, Ordering::SeqCst);

        if let Ok(mut stdin_guard) = state.stdin.lock() {
            *stdin_guard = None;
        }

        let pid_opt = state.pid.lock().ok().and_then(|mut g| g.take());
        if let Some(pid) = pid_opt {
            if cfg!(target_os = "windows") {
                let _ = new_bg_cmd("taskkill")
                    .args(["/F", "/T", "/PID", &pid.to_string()])
                    .output();
            } else {
                let _ = new_bg_cmd("kill")
                    .args(["-9", &pid.to_string()])
                    .output();
            }
            let msg = "Processo de ativação interrompido pelo usuário.".to_string();
            append_log("PARADO", &msg);
            let _ = app.emit(
                "install-progress",
                ProgressPayload {
                    percent: 0,
                    stage: "Interrompido".to_string(),
                    message: msg.clone(),
                    error: true,
                },
            );
            Ok(msg)
        } else {
            let msg = "Execução interrompida.".to_string();
            append_log("PARADO", &msg);
            let _ = app.emit(
                "install-progress",
                ProgressPayload {
                    percent: 0,
                    stage: "Interrompido".to_string(),
                    message: msg.clone(),
                    error: true,
                },
            );
            Ok(msg)
        }
    })
    .await
    .map_err(|e| format!("Erro ao interromper processo: {}", e))?
}

fn extract_missing_module(line: &str) -> Option<String> {
    let marker = "No module named '";
    let idx = line.find(marker)?;
    let rest = &line[idx + marker.len()..];
    let end = rest.find('\'')?;
    let full_mod = &rest[..end];
    let root_mod = full_mod.split('.').next().unwrap_or(full_mod).trim();
    if root_mod.is_empty() {
        None
    } else if root_mod.eq_ignore_ascii_case("frida") {
        Some("frida==16.5.9".to_string())
    } else {
        Some(root_mod.to_string())
    }
}

fn is_encoding_error(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("unicodedecodeerror")
        || lower.contains("unicodeencodeerror")
        || lower.contains("'charmap' codec")
        || lower.contains("'ascii' codec")
}

#[tauri::command]
fn run_installation(app: AppHandle, plan: String, folder: Option<String>) {
    append_log("INSTALL", &format!("Iniciando ativação inteligente do plano: {} (pasta: {:?})", plan, folder));
    {
        let state = app.state::<ActiveProcessState>();
        state.cancelled.store(false, Ordering::SeqCst);
    }
    let app_handle = app.clone();
    std::thread::spawn(move || {
        let folder_path = folder
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);

        let Some(dir) = folder_path else {
            let msg = "Selecione primeiro a pasta ou .zip do plano clicando em '+ Selecionar pasta'.".to_string();
            append_log("ERRO", &msg);
            let _ = app_handle.emit(
                "install-progress",
                ProgressPayload {
                    percent: 0,
                    stage: "Aviso".to_string(),
                    message: msg,
                    error: true,
                },
            );
            return;
        };

        if !dir.exists() || !dir.is_dir() {
            let msg = format!("A pasta selecionada não foi encontrada: {}", dir.display());
            append_log("ERRO", &msg);
            let _ = app_handle.emit(
                "install-progress",
                ProgressPayload {
                    percent: 0,
                    stage: "Erro".to_string(),
                    message: msg,
                    error: true,
                },
            );
            return;
        }

        let Some(script_path) = find_entry_script_in_folder(&dir, &plan) else {
            let msg = format!("Nenhum script de ativação (.py / .bat) encontrado em '{}'.", dir.display());
            append_log("ERRO", &msg);
            let _ = app_handle.emit(
                "install-progress",
                ProgressPayload {
                    percent: 0,
                    stage: "Erro".to_string(),
                    message: msg,
                    error: true,
                },
            );
            return;
        };

        let script_name = script_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("script")
            .to_string();
        let is_bat = script_name.to_lowercase().ends_with(".bat");
        let (_, _, python_cmd) = detect_python();

        // Garante conexão ADB nas portas padrão do emulador antes de ativar
        if let Some(adb_bin) = get_running_mumu_exe_path()
            .and_then(|exe| Path::new(&exe).parent().map(|p| p.join("adb.exe")))
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().to_string())
            .or_else(|| {
                let c = find_adb_binary(None);
                if c != "adb" { Some(c) } else { None }
            })
        {
            for port in ["16384", "7555", "16416"] {
                let _ = run_capture(&adb_bin, &["connect", &format!("127.0.0.1:{}", port)]);
            }
        }

        for attempt in 1..=4 {
            if app_handle.state::<ActiveProcessState>().cancelled.load(Ordering::SeqCst) {
                return;
            }
            let pct_base = (attempt * 20).min(80) as u8;
            let _ = app_handle.emit(
                "install-progress",
                ProgressPayload {
                    percent: pct_base,
                    stage: format!("Ativando ({}/4)", attempt),
                    message: format!("Executando {} para o plano {}...", script_name, plan.to_uppercase()),
                    error: false,
                },
            );

            let mut cmd = if is_bat {
                let mut c = new_bg_cmd("cmd");
                c.args(["/C", &format!("chcp 65001 >nul && call \"{}\"", script_path.display())]);
                c
            } else {
                let mut c = new_bg_cmd(python_cmd);
                c.args(["-X", "utf8", "-u", &script_path.to_string_lossy()]);
                c
            };

            let work_dir = script_path.parent().unwrap_or(&dir);
            cmd.current_dir(work_dir)
                .env("PYTHONUTF8", "1")
                .env("PYTHONIOENCODING", "utf-8")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            match cmd.spawn() {
                Ok(mut proc) => {
                    {
                        let state = app_handle.state::<ActiveProcessState>();
                        if let Ok(mut p_guard) = state.pid.lock() {
                            *p_guard = Some(proc.id());
                        };
                        if let Some(stdin) = proc.stdin.take() {
                            if let Ok(mut s_guard) = state.stdin.lock() {
                                *s_guard = Some(stdin);
                            };
                        };
                    }

                    let captured_lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
                    let err_lines_ref = captured_lines.clone();

                    let stderr_handle = proc.stderr.take().map(|stderr| {
                        let err_app = app_handle.clone();
                        std::thread::spawn(move || {
                            let reader = BufReader::new(stderr);
                            for line in reader.lines().flatten() {
                                let clean = line.trim_end().to_string();
                                if !clean.is_empty() {
                                    if let Ok(mut vec) = err_lines_ref.lock() {
                                        vec.push(clean.clone());
                                    }
                                    append_log("STDERR", &clean);
                                    let _ = err_app.emit(
                                        "install-progress",
                                        ProgressPayload {
                                            percent: 65,
                                            stage: "Aviso".to_string(),
                                            message: clean,
                                            error: false,
                                        },
                                    );
                                }
                            }
                        })
                    });

                    if let Some(stdout) = proc.stdout.take() {
                        let reader = BufReader::new(stdout);
                        for line in reader.lines().flatten() {
                            let clean = line.trim_end().to_string();
                            if clean.is_empty() {
                                continue;
                            }
                            if let Ok(mut vec) = captured_lines.lock() {
                                vec.push(clean.clone());
                            }
                            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&clean) {
                                let payload = ProgressPayload {
                                    percent: parsed["percent"].as_u64().unwrap_or(65) as u8,
                                    stage: parsed["stage"].as_str().unwrap_or("Executando").to_string(),
                                    message: parsed["message"].as_str().unwrap_or("").to_string(),
                                    error: parsed["error"].as_bool().unwrap_or(false),
                                };
                                append_log(
                                    if payload.error { "ERRO" } else { "INSTALL" },
                                    &format!("[{}%] {} — {}", payload.percent, payload.stage, payload.message),
                                );
                                let _ = app_handle.emit("install-progress", payload);
                            } else {
                                append_log("SAIDA", &clean);
                                let _ = app_handle.emit(
                                    "install-progress",
                                    ProgressPayload {
                                        percent: 70,
                                        stage: "Executando".to_string(),
                                        message: clean,
                                        error: false,
                                    },
                                );
                            }
                        }
                    }

                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }

                    {
                        let state = app_handle.state::<ActiveProcessState>();
                        if let Ok(mut s_guard) = state.stdin.lock() {
                            *s_guard = None;
                        };
                        if let Ok(mut p_guard) = state.pid.lock() {
                            *p_guard = None;
                        };
                    }

                    let exit_ok = proc.wait().map(|s| s.success()).unwrap_or(false);
                    if app_handle.state::<ActiveProcessState>().cancelled.load(Ordering::SeqCst) {
                        return;
                    }
                    if exit_ok {
                        let msg = format!("Ativação concluída com sucesso ({}).", script_name);
                        append_log("INSTALL", &msg);
                        let _ = app_handle.emit(
                            "install-progress",
                            ProgressPayload {
                                percent: 100,
                                stage: "Concluído".to_string(),
                                message: msg,
                                error: false,
                            },
                        );
                        return;
                    }

                    // Auto-reparo inteligente antes de tentar novamente
                    let combined = captured_lines
                        .lock()
                        .map(|v| v.join("\n"))
                        .unwrap_or_default();

                    if !is_bat {
                        if let Some(missing_pkg) = extract_missing_module(&combined) {
                            let fix_msg = format!("Auto-reparo: instalando pacote Python '{}'...", missing_pkg);
                            append_log("AUTO-REPARO", &fix_msg);
                            let _ = app_handle.emit(
                                "install-progress",
                                ProgressPayload {
                                    percent: 40,
                                    stage: "Auto-reparo".to_string(),
                                    message: fix_msg,
                                    error: false,
                                },
                            );
                            let _ = run_capture(python_cmd, &["-m", "pip", "install", &missing_pkg]);
                            continue;
                        }

                        if is_encoding_error(&combined) {
                            if let Ok(content) = fs::read_to_string(&script_path) {
                                let _ = fs::write(&script_path, content.as_bytes());
                                let fix_msg = format!("Auto-reparo: normalizando codificação UTF-8 de {}.", script_name);
                                append_log("AUTO-REPARO", &fix_msg);
                                continue;
                            }
                        }
                    }

                    let err_msg = format!("{} encerrado com erro (tentativa {}/4).", script_name, attempt);
                    append_log("ERRO", &err_msg);
                    let _ = app_handle.emit(
                        "install-progress",
                        ProgressPayload {
                            percent: 100,
                            stage: "Erro".to_string(),
                            message: err_msg,
                            error: true,
                        },
                    );
                    return;
                }
                Err(err) => {
                    let msg = format!("Não foi possível iniciar {}: {}", script_name, err);
                    append_log("ERRO", &msg);
                    let _ = app_handle.emit(
                        "install-progress",
                        ProgressPayload {
                            percent: 100,
                            stage: "Erro".to_string(),
                            message: msg,
                            error: true,
                        },
                    );
                    return;
                }
            }
        }
    });
}

fn main() {
    tauri::Builder::default()
        .manage(ActiveProcessState {
            stdin: Mutex::new(None),
            pid: Mutex::new(None),
            cancelled: Arc::new(AtomicBool::new(false)),
        })
        .setup(|_app| {
            append_log("SISTEMA", "G Pro • Ultra iniciado.");
            // Ao abrir o sistema, inicia automaticamente a instância configurada do usuário (ex: Android 12) se ainda não estiver aberta
            std::thread::spawn(|| {
                if get_running_mumu_exe_path().is_none() {
                    let _ = launch_mumu_sync(None);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            check_environment,
            launch_mumu,
            shutdown_mumu,
            write_log,
            get_log_path,
            open_log_file,
            window_control,
            select_folder,
            send_process_input,
            stop_installation,
            run_terminal_command,
            run_installation
        ])
        .run(tauri::generate_context!())
        .expect("Erro ao iniciar G Pro • Ultra");
}
