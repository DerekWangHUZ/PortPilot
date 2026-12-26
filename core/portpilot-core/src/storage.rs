use crate::error::{PortPilotError, Result};
use crate::models::{AppConfig, BackupSnapshotMeta, HistoryEntry};
use chrono::Local;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PortableStorage {
    pub data_dir: PathBuf,
    pub portable_mode: bool,
    pub config_path: PathBuf,
    pub backups_dir: PathBuf,
    pub history_path: PathBuf,
    pub logs_dir: PathBuf,
}

impl PortableStorage {
    /// Resolves the portable data directory:
    /// 1. Explicit `override_dir` if non-empty
    /// 2. `<exe_dir>/data` if writable (true portable mode)
    /// 3. Fallback to `%LOCALAPPDATA%\PortPilot` if exe dir is read-only
    pub fn resolve(override_dir: Option<&str>) -> Result<Self> {
        let (data_dir, portable_mode) = if let Some(dir) = override_dir.filter(|s| !s.trim().is_empty()) {
            let p = PathBuf::from(dir.trim());
            fs::create_dir_all(&p)?;
            (p, true)
        } else {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("."));
            let candidate = exe_dir.join("data");
            if try_ensure_writable(&candidate) {
                (candidate, true)
            } else {
                let fallback = std::env::var("LOCALAPPDATA")
                    .map(|l| PathBuf::from(l).join("PortPilot"))
                    .unwrap_or_else(|_| PathBuf::from("data"));
                fs::create_dir_all(&fallback)?;
                (fallback, false)
            }
        };

        let backups_dir = data_dir.join("backups");
        let logs_dir = data_dir.join("logs");
        fs::create_dir_all(&backups_dir)?;
        fs::create_dir_all(&logs_dir)?;

        Ok(Self {
            config_path: data_dir.join("config.json"),
            backups_dir,
            history_path: data_dir.join("history.jsonl"),
            logs_dir,
            data_dir,
            portable_mode,
        })
    }

    pub fn load_config(&self) -> Result<AppConfig> {
        if !self.config_path.exists() {
            let cfg = AppConfig::default();
            self.save_config(&cfg)?;
            return Ok(cfg);
        }
        let raw = fs::read_to_string(&self.config_path)?;
        let cfg: AppConfig = serde_json::from_str(&raw)?;
        Ok(cfg)
    }

    pub fn save_config(&self, config: &AppConfig) -> Result<()> {
        let json = serde_json::to_string_pretty(config)?;
        atomic_write(&self.config_path, json.as_bytes())
    }

    /// Creates a backup snapshot of Clash Verge Rev's `Script.js`, `clash-verge.yaml`,
    /// and PortPilot's `config.json`.
    pub fn create_backup(
        &self,
        reason: &str,
        config: &AppConfig,
        script_js_path: Option<&Path>,
        runtime_yaml_path: Option<&Path>,
        max_backups: usize,
    ) -> Result<BackupSnapshotMeta> {
        let now = Local::now();
        let short_id = &Uuid::new_v4().simple().to_string()[..6];
        let id = format!("{}_{}", now.format("%Y%m%d_%H%M%S"), short_id);
        let snap_dir = self.backups_dir.join(&id);
        fs::create_dir_all(&snap_dir)?;

        let mut has_script_bak = false;
        let mut script_sha256 = None;
        if let Some(p) = script_js_path {
            if p.exists() {
                let bytes = fs::read(p)?;
                script_sha256 = Some(hex_sha256(&bytes));
                fs::write(snap_dir.join("Script.js.bak"), bytes)?;
                has_script_bak = true;
            }
        }

        let mut has_runtime_yaml_bak = false;
        if let Some(p) = runtime_yaml_path {
            if p.exists() {
                fs::copy(p, snap_dir.join("clash-verge.yaml.bak"))?;
                has_runtime_yaml_bak = true;
            }
        }

        let config_json = serde_json::to_string_pretty(config)?;
        fs::write(snap_dir.join("config.json.bak"), config_json)?;

        let meta = BackupSnapshotMeta {
            id: id.clone(),
            created_at: now.to_rfc3339(),
            reason: reason.to_string(),
            enabled_port_count: config.ports.iter().filter(|p| p.enabled).count(),
            total_port_count: config.ports.len(),
            has_script_bak,
            has_runtime_yaml_bak,
            has_config_bak: true,
            script_sha256,
        };

        let manifest = serde_json::to_string_pretty(&meta)?;
        atomic_write(&snap_dir.join("manifest.json"), manifest.as_bytes())?;

        self.prune_old_backups(max_backups.max(1));
        Ok(meta)
    }

    pub fn list_backups(&self) -> Result<Vec<BackupSnapshotMeta>> {
        let mut list = Vec::new();
        if !self.backups_dir.exists() {
            return Ok(list);
        }
        for entry in fs::read_dir(&self.backups_dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                let manifest = entry.path().join("manifest.json");
                if manifest.exists() {
                    if let Ok(raw) = fs::read_to_string(&manifest) {
                        if let Ok(meta) = serde_json::from_str::<BackupSnapshotMeta>(&raw) {
                            list.push(meta);
                        }
                    }
                }
            }
        }
        list.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(list)
    }

    pub fn backup_dir(&self, backup_id: &str) -> Result<PathBuf> {
        // Prevent path traversal
        if backup_id.contains("..") || backup_id.contains('/') || backup_id.contains('\\') {
            return Err(PortPilotError::InvalidInput("无效的备份 ID".to_string()));
        }
        let dir = self.backups_dir.join(backup_id);
        if !dir.exists() {
            return Err(PortPilotError::NotFound(format!("未找到备份快照: {}", backup_id)));
        }
        Ok(dir)
    }

    pub fn delete_backup(&self, backup_id: &str) -> Result<()> {
        let dir = self.backup_dir(backup_id)?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn prune_old_backups(&self, max_backups: usize) {
        if let Ok(list) = self.list_backups() {
            if list.len() > max_backups {
                for old in &list[max_backups..] {
                    let _ = fs::remove_dir_all(self.backups_dir.join(&old.id));
                }
            }
        }
    }

    pub fn append_history(&self, entry: &HistoryEntry) -> Result<()> {
        let line = serde_json::to_string(entry)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.history_path)?;
        writeln!(file, "{}", line)?;
        Ok(())
    }

    pub fn read_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        if !self.history_path.exists() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&self.history_path)?;
        let reader = BufReader::new(file);
        let mut entries: Vec<HistoryEntry> = reader
            .lines()
            .map_while(|l| l.ok())
            .filter_map(|line| serde_json::from_str::<HistoryEntry>(&line).ok())
            .collect();
        entries.reverse();
        if limit > 0 && entries.len() > limit {
            entries.truncate(limit);
        }
        Ok(entries)
    }

    pub fn clear_history(&self) -> Result<()> {
        if self.history_path.exists() {
            fs::write(&self.history_path, "")?;
        }
        Ok(())
    }

    /// Reads the latest `max_lines` from PortPilot's rotating log files under `./data/logs/`.
    pub fn read_app_logs(&self, max_lines: usize) -> Result<Vec<String>> {
        if !self.logs_dir.exists() {
            return Ok(Vec::new());
        }
        let mut log_files: Vec<PathBuf> = fs::read_dir(&self.logs_dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        log_files.sort();
        let Some(latest) = log_files.last() else {
            return Ok(Vec::new());
        };
        let raw = fs::read_to_string(latest)?;
        let mut lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
        if max_lines > 0 && lines.len() > max_lines {
            lines = lines.split_off(lines.len() - max_lines);
        }
        Ok(lines)
    }
}

pub fn atomic_write(path: &Path, content: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file"),
        &Uuid::new_v4().simple().to_string()[..8]
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(content)?;
        f.sync_all()?;
    }
    fs::rename(&tmp_path, path)?;
    Ok(())
}

fn try_ensure_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".portpilot_write_probe");
    if fs::write(&probe, b"ok").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}
