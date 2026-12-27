use crate::error::{PortPilotError, Result};
use crate::models::AppSettings;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ClashVergePaths {
    pub data_dir: PathBuf,
    pub script_js: PathBuf,
    pub merge_yaml: PathBuf,
    pub runtime_yaml: PathBuf,
    pub config_yaml: PathBuf,
    pub verge_yaml: PathBuf,
    pub mihomo_exe: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct TcpListenerOwner {
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
}

impl ClashVergePaths {
    pub fn discover(settings: &AppSettings) -> Result<Self> {
        let data_dir = if let Some(custom) = &settings.clash_verge_data_dir {
            let p = PathBuf::from(custom.trim());
            if !custom.trim().is_empty() && p.exists() {
                p
            } else {
                find_default_data_dir()?
            }
        } else {
            find_default_data_dir()?
        };

        let mihomo_exe = if let Some(custom) = &settings.mihomo_exe_path {
            let p = PathBuf::from(custom.trim());
            if !custom.trim().is_empty() && p.exists() {
                Some(p)
            } else {
                find_mihomo_exe()
            }
        } else {
            find_mihomo_exe()
        };

        Ok(Self {
            script_js: data_dir.join("profiles").join("Script.js"),
            merge_yaml: data_dir.join("profiles").join("Merge.yaml"),
            runtime_yaml: data_dir.join("clash-verge.yaml"),
            config_yaml: data_dir.join("config.yaml"),
            verge_yaml: data_dir.join("verge.yaml"),
            data_dir,
            mihomo_exe,
        })
    }
}

fn find_default_data_dir() -> Result<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        let base = PathBuf::from(appdata);
        candidates.push(base.join("io.github.clash-verge-rev.clash-verge-rev"));
        candidates.push(base.join("clash-verge"));
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        candidates.push(PathBuf::from(profile).join(".config").join("clash-verge"));
    }
    for c in &candidates {
        if c.exists() {
            return Ok(c.clone());
        }
    }
    Err(PortPilotError::ClashVergeNotFound(format!(
        "未找到 Clash Verge Rev 数据目录，已检查: {:?}",
        candidates
    )))
}

fn find_mihomo_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(PathBuf::from(&pf).join("Clash Verge").join("verge-mihomo.exe"));
        candidates.push(PathBuf::from(&pf).join("Clash Verge").join("verge-mihomo-alpha.exe"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(&local)
                .join("Programs")
                .join("Clash Verge")
                .join("verge-mihomo.exe"),
        );
    }
    candidates.into_iter().find(|p| p.exists())
}

/// Enumerates live Clash Verge / Mihomo named pipes in `\\.\pipe\`, sorted by priority:
/// 1. `verge-mihomo-production-*` (Service Mode / TUN)
/// 2. `verge-mihomo-sidecar-*` (Sidecar Mode)
/// 3. Any other `*verge-mihomo*` pipe
pub fn discover_verge_mihomo_pipes() -> Vec<String> {
    let mut pipes: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(r"\\.\pipe\") {
        for entry in entries.flatten() {
            if let Ok(name) = entry.file_name().into_string() {
                let lower = name.to_ascii_lowercase();
                if lower.contains("verge-mihomo") {
                    pipes.push(format!(r"\\.\pipe\{}", name));
                }
            }
        }
    }
    pipes.sort_by_key(|p| {
        let lower = p.to_ascii_lowercase();
        if lower.contains("production") {
            0
        } else if lower.contains("sidecar") {
            1
        } else {
            2
        }
    });
    pipes
}

#[derive(Debug, Clone, Default)]
pub struct ParsedControllerHints {
    pub pipe_path: Option<String>,
    pub tcp_addr: Option<String>,
    pub secret: Option<String>,
    pub reserved_ports: Vec<u16>,
    pub enable_tun_mode_verge: bool,
}

/// Reads `clash-verge.yaml`, `config.yaml`, and `verge.yaml` to extract fallback controller hints
/// and Clash Verge's own reserved ports (mixed-port, socks-port, port).
pub fn read_controller_hints(paths: &ClashVergePaths) -> ParsedControllerHints {
    let mut hints = ParsedControllerHints::default();

    for yaml_path in [&paths.runtime_yaml, &paths.config_yaml] {
        if let Ok(content) = std::fs::read_to_string(yaml_path) {
            if let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(&content) {
                if hints.pipe_path.is_none() {
                    if let Some(s) = doc.get("external-controller-pipe").and_then(|v| v.as_str()) {
                        if !s.trim().is_empty() {
                            hints.pipe_path = Some(s.trim().to_string());
                        }
                    }
                }
                if hints.tcp_addr.is_none() {
                    if let Some(s) = doc.get("external-controller").and_then(|v| v.as_str()) {
                        if !s.trim().is_empty() {
                            hints.tcp_addr = Some(s.trim().to_string());
                        }
                    }
                }
                if hints.secret.is_none() {
                    if let Some(s) = doc.get("secret").and_then(|v| v.as_str()) {
                        if !s.trim().is_empty() {
                            hints.secret = Some(s.trim().to_string());
                        }
                    }
                }
                for key in ["mixed-port", "port", "socks-port", "redir-port", "tproxy-port"] {
                    if let Some(p) = doc.get(key).and_then(|v| v.as_u64()) {
                        if p > 0 && p <= 65535 && !hints.reserved_ports.contains(&(p as u16)) {
                            hints.reserved_ports.push(p as u16);
                        }
                    }
                }
            }
        }
    }

    if let Ok(content) = std::fs::read_to_string(&paths.verge_yaml) {
        if let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(&content) {
            hints.enable_tun_mode_verge = doc
                .get("enable_tun_mode")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            for key in ["verge_mixed_port", "verge_socks_port", "verge_port"] {
                if let Some(p) = doc.get(key).and_then(|v| v.as_u64()) {
                    if p > 0 && p <= 65535 && !hints.reserved_ports.contains(&(p as u16)) {
                        hints.reserved_ports.push(p as u16);
                    }
                }
            }
        }
    }

    hints
}

/// Queries Windows IP Helper API for all active IPv4 TCP listeners and their owning PIDs/process names.
pub fn scan_listening_tcp_ports() -> HashMap<u16, TcpListenerOwner> {
    use windows_sys::Win32::Foundation::NO_ERROR;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut result = HashMap::new();
    let mut size: u32 = 0;

    unsafe {
        let _ = GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if size == 0 {
            return result;
        }
        let mut buffer = vec![0u8; size as usize];
        let ret = GetExtendedTcpTable(
            buffer.as_mut_ptr() as *mut _,
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if ret != NO_ERROR {
            return result;
        }
        let table = &*(buffer.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let count = table.dwNumEntries as usize;
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
        let pid_names = snapshot_process_names();
        for row in rows {
            let port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
            let pid = row.dwOwningPid;
            let process_name = pid_names
                .get(&pid)
                .cloned()
                .or_else(|| query_process_name(pid))
                .unwrap_or_else(|| format!("PID {}", pid));
            result.entry(port).or_insert(TcpListenerOwner {
                port,
                pid,
                process_name,
            });
        }
    }

    result
}

/// Enumerates all running PIDs -> executable filenames via `CreateToolhelp32Snapshot`.
/// Unlike `OpenProcess`, this works for `SYSTEM`-owned services (such as `verge-mihomo.exe`
/// launched by `clash-verge-service`) from a standard non-elevated user process.
fn snapshot_process_names() -> HashMap<u32, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut map = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return map;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if !name.is_empty() {
                    map.insert(entry.th32ProcessID, name);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    map
}

fn query_process_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return Some("System Idle".to_string());
    }
    if pid == 4 {
        return Some("System".to_string());
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok != 0 && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let file_name = Path::new(&full)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or(full);
            Some(file_name)
        } else {
            None
        }
    }
}

pub fn is_mihomo_process(process_name: &str) -> bool {
    let lower = process_name.to_ascii_lowercase();
    lower.contains("mihomo") || lower.contains("clash")
}

/// Finds the next available port starting from `start_port`, avoiding existing mappings,
/// Clash Verge reserved ports, and currently occupied OS TCP listeners.
pub fn find_next_available_port(
    start_port: u16,
    used_ports: &[u16],
    reserved_ports: &[u16],
    os_listeners: &HashMap<u16, TcpListenerOwner>,
) -> Option<u16> {
    let mut candidate = start_port.max(1024);
    for _ in 0..55000 {
        if !used_ports.contains(&candidate)
            && !reserved_ports.contains(&candidate)
            && !os_listeners.contains_key(&candidate)
        {
            return Some(candidate);
        }
        candidate = if candidate == 65535 { 1024 } else { candidate + 1 };
    }
    None
}
