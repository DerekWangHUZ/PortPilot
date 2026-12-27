use crate::clash_verge::{
    find_next_available_port, is_mihomo_process, read_controller_hints, scan_listening_tcp_ports,
    ClashVergePaths,
};
use crate::config_patcher::{
    has_managed_block, parse_ports_from_script_js, patch_runtime_yaml, patch_script_js,
    strip_managed_block, validate_with_mihomo,
};
use crate::error::{PortPilotError, Result};
use crate::mihomo_client::MihomoClient;
use crate::models::*;
use crate::speedtest::{test_nodes_batch, test_port_e2e};
use crate::storage::{atomic_write, PortableStorage};
use crate::tun_compat::analyze_tun_compatibility;
use chrono::Local;
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;
use uuid::Uuid;

pub struct PortPilotEngine {
    pub storage: PortableStorage,
    config: RwLock<AppConfig>,
    cv_paths: RwLock<Option<ClashVergePaths>>,
    client: RwLock<Option<MihomoClient>>,
    core_status: RwLock<CoreStatus>,
}

impl PortPilotEngine {
    pub async fn new(data_dir_override: Option<&str>) -> Result<Arc<Self>> {
        let storage = PortableStorage::resolve(data_dir_override)?;
        let config = storage.load_config()?;
        let initial_status = CoreStatus {
            data_dir: storage.data_dir.to_string_lossy().to_string(),
            portable_mode: storage.portable_mode,
            ..Default::default()
        };

        let engine = Arc::new(Self {
            storage,
            config: RwLock::new(config),
            cv_paths: RwLock::new(None),
            client: RwLock::new(None),
            core_status: RwLock::new(initial_status),
        });

        // Best-effort initial connect (never fail startup if Clash Verge is closed)
        let _ = engine.reconnect().await;
        Ok(engine)
    }

    pub async fn get_client(&self) -> Result<MihomoClient> {
        if let Some(c) = self.client.read().await.clone() {
            return Ok(c);
        }
        self.reconnect().await?;
        self.client
            .read()
            .await
            .clone()
            .ok_or_else(|| PortPilotError::Mihomo("尚未连接到 Clash Verge Rev / Mihomo 内核".into()))
    }

    pub async fn reconnect(&self) -> Result<CoreStatus> {
        let started = Instant::now();
        let settings = self.config.read().await.settings.clone();

        let paths = match ClashVergePaths::discover(&settings) {
            Ok(p) => {
                *self.cv_paths.write().await = Some(p.clone());
                Some(p)
            }
            Err(e) => {
                let mut st = self.core_status.write().await;
                st.connected = false;
                st.last_error = Some(e.to_string());
                return Err(e);
            }
        };

        let cv = paths.as_ref().unwrap();
        let hints = read_controller_hints(cv);

        match MihomoClient::discover(&settings, &hints).await {
            Ok((client, version)) => {
                let live_cfg = client.get_configs().await.unwrap_or_default();
                let tun_enabled = live_cfg
                    .get("tun")
                    .and_then(|t| t.get("enable"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(hints.enable_tun_mode_verge);
                let mixed_port = live_cfg
                    .get("mixed-port")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(7897) as u16;
                let mode = live_cfg
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("rule")
                    .to_string();

                let status = CoreStatus {
                    connected: true,
                    mihomo_version: Some(version.clone()),
                    transport_kind: client.transport().kind_label().to_string(),
                    transport_endpoint: client.transport().endpoint_label(),
                    clash_verge_mode: client.transport().clash_verge_mode().to_string(),
                    clash_verge_data_dir: cv.data_dir.to_string_lossy().to_string(),
                    mihomo_exe_path: cv.mihomo_exe.as_ref().map(|p| p.to_string_lossy().to_string()),
                    tun_enabled,
                    mixed_port,
                    mode,
                    data_dir: self.storage.data_dir.to_string_lossy().to_string(),
                    portable_mode: self.storage.portable_mode,
                    last_error: None,
                };

                *self.client.write().await = Some(client.clone());
                *self.core_status.write().await = status.clone();

                // If local portable config has no ports yet, automatically adopt any active
                // PortPilot-managed ports persisted in Clash Verge Rev's profiles/Script.js.
                self.adopt_existing_ports_if_empty(cv, Some(&client)).await;

                tracing::info!(
                    version = %version,
                    mode = %status.clash_verge_mode,
                    endpoint = %status.transport_endpoint,
                    "Connected to Mihomo core"
                );
                self.record_history(
                    "reconnect",
                    &status.clash_verge_mode,
                    true,
                    started.elapsed().as_millis() as u64,
                    &format!("已连接 Mihomo {} ({})", version, status.clash_verge_mode),
                    Some(status.transport_endpoint.clone()),
                );
                Ok(status)
            }
            Err(e) => {
                let status = CoreStatus {
                    connected: false,
                    clash_verge_data_dir: cv.data_dir.to_string_lossy().to_string(),
                    mihomo_exe_path: cv.mihomo_exe.as_ref().map(|p| p.to_string_lossy().to_string()),
                    data_dir: self.storage.data_dir.to_string_lossy().to_string(),
                    portable_mode: self.storage.portable_mode,
                    last_error: Some(e.to_string()),
                    ..Default::default()
                };
                *self.client.write().await = None;
                *self.core_status.write().await = status;
                // Even if core isn't reachable yet, adopt managed ports from Script.js if local config is empty.
                self.adopt_existing_ports_if_empty(cv, None).await;
                tracing::warn!(error = %e, "Failed to connect to Mihomo core");
                Err(e)
            }
        }
    }

    pub async fn get_dashboard(&self) -> Result<DashboardSummary> {
        let mut status = self.core_status.read().await.clone();
        let client_opt = self.client.read().await.clone();

        let mut proxy_map: HashMap<String, ProxyNodeInfo> = HashMap::new();
        let mut selectable_count = 0usize;

        if let Some(client) = client_opt {
            match client.get_configs().await {
                Ok(cfg) => {
                    status.connected = true;
                    status.tun_enabled = cfg
                        .get("tun")
                        .and_then(|t| t.get("enable"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    status.mixed_port = cfg
                        .get("mixed-port")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(status.mixed_port as u64)
                        as u16;
                    status.mode = cfg
                        .get("mode")
                        .and_then(|v| v.as_str())
                        .unwrap_or("rule")
                        .to_string();
                    status.last_error = None;
                    *self.core_status.write().await = status.clone();
                }
                Err(e) => {
                    status.connected = false;
                    status.last_error = Some(e.to_string());
                    *self.core_status.write().await = status.clone();
                }
            }
            if let Ok(proxies) = client.list_proxies().await {
                for p in proxies {
                    if !p.is_group && p.name != "DIRECT" && p.name != "REJECT" {
                        selectable_count += 1;
                    }
                    proxy_map.insert(p.name.clone(), p);
                }
            }
        }

        let os_listeners = scan_listening_tcp_ports();
        let ports_snapshot = self.config.read().await.ports.clone();

        let mut ports_with_status = Vec::with_capacity(ports_snapshot.len());
        let mut enabled_count = 0usize;
        let mut listening_count = 0usize;
        let mut drift_count = 0usize;

        for m in ports_snapshot {
            if m.enabled {
                enabled_count += 1;
            }
            let owner = os_listeners.get(&m.port);
            let listening = owner.is_some();
            let owned_by_mihomo = owner
                .map(|o| is_mihomo_process(&o.process_name))
                .unwrap_or(false);
            let (conflict_pid, conflict_process) = match owner {
                Some(o) if !is_mihomo_process(&o.process_name) => {
                    (Some(o.pid), Some(o.process_name.clone()))
                }
                _ => (None, None),
            };

            let group_name = m.group_name();
            let live_selected_node = proxy_map.get(&group_name).and_then(|g| g.now.clone());

            let node_missing = m.route_mode == PortRouteMode::FixedNode
                && !proxy_map.is_empty()
                && !m.selected_node.is_empty()
                && m.selected_node != "DIRECT"
                && m.selected_node != "REJECT"
                && !proxy_map.contains_key(&m.selected_node);

            let drift_detected = if m.enabled {
                !owned_by_mihomo
                    || (m.route_mode == PortRouteMode::FixedNode
                        && live_selected_node.as_deref() != Some(m.selected_node.as_str()))
            } else {
                owned_by_mihomo
            };

            if m.enabled && owned_by_mihomo {
                listening_count += 1;
            }
            if drift_detected && status.connected {
                drift_count += 1;
            }

            let status_label = if conflict_pid.is_some() {
                format!("端口冲突 ({})", conflict_process.as_deref().unwrap_or("其他进程"))
            } else if !m.enabled {
                if owned_by_mihomo {
                    "待同步".to_string()
                } else {
                    "已停用".to_string()
                }
            } else if node_missing {
                "节点失效".to_string()
            } else if owned_by_mihomo {
                if drift_detected && status.connected {
                    "节点偏移".to_string()
                } else {
                    "监听中".to_string()
                }
            } else {
                "未监听".to_string()
            };

            ports_with_status.push(PortWithStatus {
                runtime: PortRuntimeStatus {
                    id: m.id.clone(),
                    port: m.port,
                    listening,
                    owned_by_mihomo,
                    conflict_pid,
                    conflict_process,
                    live_selected_node,
                    node_missing,
                    drift_detected,
                    status_label,
                },
                mapping: m,
            });
        }

        Ok(DashboardSummary {
            core: status,
            ports: ports_with_status,
            proxy_count: selectable_count,
            enabled_count,
            listening_count,
            drift_count,
        })
    }

    pub async fn list_proxies(&self) -> Result<Vec<ProxyNodeInfo>> {
        let client = self.get_client().await?;
        client.list_proxies().await
    }

    pub async fn next_available_port(&self) -> u16 {
        let cfg = self.config.read().await;
        let used: Vec<u16> = cfg.ports.iter().map(|p| p.port).collect();
        let reserved = self
            .cv_paths
            .read()
            .await
            .as_ref()
            .map(|cv| read_controller_hints(cv).reserved_ports)
            .unwrap_or_else(|| vec![7897, 7898, 7899, 9097]);
        let os_listeners = scan_listening_tcp_ports();
        find_next_available_port(cfg.settings.default_start_port, &used, &reserved, &os_listeners)
            .unwrap_or(10001)
    }

    pub async fn upsert_port(&self, mut mapping: PortMapping, apply_now: bool) -> Result<PortMapping> {
        let started = Instant::now();
        if mapping.port < 1024 {
            return Err(PortPilotError::InvalidInput("端口号必须 >= 1024".into()));
        }
        if mapping.listen.trim().is_empty() {
            mapping.listen = "127.0.0.1".to_string();
        }
        if mapping.id.trim().is_empty() {
            mapping.id = Uuid::new_v4().to_string();
        }
        if mapping.name.trim().is_empty() {
            mapping.name = format!("端口 {}", mapping.port);
        }

        {
            let mut cfg = self.config.write().await;
            if cfg
                .ports
                .iter()
                .any(|p| p.port == mapping.port && p.id != mapping.id)
            {
                return Err(PortPilotError::InvalidInput(format!(
                    "端口 {} 已存在，请选择其他端口",
                    mapping.port
                )));
            }
            if let Some(pos) = cfg.ports.iter().position(|p| p.id == mapping.id) {
                cfg.ports[pos] = mapping.clone();
            } else {
                cfg.ports.push(mapping.clone());
            }
            cfg.ports.sort_by_key(|p| p.port);
            self.storage.save_config(&cfg)?;
        }

        if apply_now {
            self.apply_all(&format!("保存端口 {}", mapping.port)).await?;
        }

        self.record_history(
            "upsert_port",
            &format!(":{}", mapping.port),
            true,
            started.elapsed().as_millis() as u64,
            &format!(
                "保存端口 {} ({}) -> {}",
                mapping.port,
                mapping.protocol.as_mihomo_type(),
                if mapping.route_mode == PortRouteMode::FollowRules {
                    "跟随分流规则"
                } else {
                    mapping.selected_node.as_str()
                }
            ),
            None,
        );
        Ok(mapping)
    }

    pub async fn batch_create_ports(&self, req: BatchPortCreateRequest) -> Result<Vec<PortMapping>> {
        let started = Instant::now();
        if req.count == 0 || req.count > 100 {
            return Err(PortPilotError::InvalidInput("批量创建数量需在 1 ~ 100 之间".into()));
        }

        let reserved = self
            .cv_paths
            .read()
            .await
            .as_ref()
            .map(|cv| read_controller_hints(cv).reserved_ports)
            .unwrap_or_else(|| vec![7897, 7898, 7899, 9097]);
        let os_listeners = scan_listening_tcp_ports();

        let mut created = Vec::with_capacity(req.count);
        {
            let mut cfg = self.config.write().await;
            let mut used: Vec<u16> = cfg.ports.iter().map(|p| p.port).collect();
            let mut cursor = req.start_port.max(1024);

            for i in 0..req.count {
                let port = find_next_available_port(cursor, &used, &reserved, &os_listeners)
                    .ok_or_else(|| PortPilotError::InvalidInput("没有足够可用的本地端口".into()))?;
                used.push(port);
                cursor = port.saturating_add(1);

                let node = req
                    .nodes
                    .get(i % req.nodes.len().max(1))
                    .cloned()
                    .unwrap_or_else(|| "DIRECT".to_string());

                let m = PortMapping {
                    id: Uuid::new_v4().to_string(),
                    name: format!("端口 {}", port),
                    port,
                    protocol: req.protocol.clone(),
                    listen: if req.listen.trim().is_empty() {
                        "127.0.0.1".to_string()
                    } else {
                        req.listen.clone()
                    },
                    enabled: req.enabled,
                    route_mode: PortRouteMode::FixedNode,
                    selected_node: node,
                    udp: true,
                    auth_username: None,
                    auth_password: None,
                    last_delay_ms: None,
                    last_tested_at: None,
                };
                cfg.ports.push(m.clone());
                created.push(m);
            }
            cfg.ports.sort_by_key(|p| p.port);
            self.storage.save_config(&cfg)?;
        }

        if req.enabled {
            self.apply_all(&format!("批量创建 {} 个端口", created.len()))
                .await?;
        }

        self.record_history(
            "batch_create_ports",
            &format!("{} ports", created.len()),
            true,
            started.elapsed().as_millis() as u64,
            &format!("批量创建 {} 个端口", created.len()),
            None,
        );
        Ok(created)
    }

    pub async fn delete_port(&self, id: &str) -> Result<()> {
        let started = Instant::now();
        let removed = {
            let mut cfg = self.config.write().await;
            let pos = cfg
                .ports
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| PortPilotError::NotFound(format!("未找到端口配置: {}", id)))?;
            let item = cfg.ports.remove(pos);
            self.storage.save_config(&cfg)?;
            item
        };

        if removed.enabled {
            self.apply_all(&format!("删除端口 {}", removed.port)).await?;
        }

        self.record_history(
            "delete_port",
            &format!(":{}", removed.port),
            true,
            started.elapsed().as_millis() as u64,
            &format!("已删除端口 {}", removed.port),
            None,
        );
        Ok(())
    }

    pub async fn toggle_port(&self, id: &str, enabled: bool) -> Result<ApplyResult> {
        let started = Instant::now();
        let port_num = {
            let mut cfg = self.config.write().await;
            let item = cfg
                .ports
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| PortPilotError::NotFound(format!("未找到端口配置: {}", id)))?;
            item.enabled = enabled;
            let num = item.port;
            self.storage.save_config(&cfg)?;
            num
        };

        let reason = if enabled {
            format!("开启端口 {}", port_num)
        } else {
            format!("关闭端口 {}", port_num)
        };
        let res = self.apply_all(&reason).await;
        match &res {
            Ok(_) => self.record_history(
                if enabled { "enable_port" } else { "disable_port" },
                &format!(":{}", port_num),
                true,
                started.elapsed().as_millis() as u64,
                &reason,
                None,
            ),
            Err(e) => self.record_history(
                if enabled { "enable_port" } else { "disable_port" },
                &format!(":{}", port_num),
                false,
                started.elapsed().as_millis() as u64,
                &format!("{} 失败", reason),
                Some(e.to_string()),
            ),
        }
        res
    }

    /// Hot-switches a port's node via `PUT /proxies/PortPilot-{port}` (zero interruption to other ports!)
    /// and persists the selection to `config.json` and `Script.js`.
    pub async fn select_port_node(
        &self,
        id: &str,
        node_name: &str,
        route_mode: Option<PortRouteMode>,
    ) -> Result<()> {
        let started = Instant::now();
        let (mapping, mode_changed) = {
            let mut cfg = self.config.write().await;
            let item = cfg
                .ports
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| PortPilotError::NotFound(format!("未找到端口配置: {}", id)))?;
            let prev_mode = item.route_mode.clone();
            if let Some(m) = route_mode {
                item.route_mode = m;
            }
            item.selected_node = node_name.to_string();
            let cloned = item.clone();
            let changed = prev_mode != cloned.route_mode;
            self.storage.save_config(&cfg)?;
            (cloned, changed)
        };

        // Always keep Script.js default node in sync
        if let Some(cv) = self.cv_paths.read().await.clone() {
            let cfg = self.config.read().await.clone();
            let orig_script = fs::read_to_string(&cv.script_js).unwrap_or_default();
            if let Ok(patched_script) = patch_script_js(
                &orig_script,
                &cfg.ports,
                &cfg.settings.tun_compat,
                cfg.settings.hide_groups_in_clash_verge,
            ) {
                let _ = atomic_write(&cv.script_js, patched_script.as_bytes());
            }
        }

        if mapping.enabled {
            if mode_changed {
                self.apply_all(&format!("切换端口 {} 路由模式", mapping.port))
                    .await?;
            } else if mapping.route_mode == PortRouteMode::FixedNode {
                let client = self.get_client().await?;
                match client.select_proxy(&mapping.group_name(), node_name).await {
                    Ok(()) => {}
                    Err(_) => {
                        // Group doesn't exist yet in live Mihomo; perform full apply
                        self.apply_all(&format!("同步端口 {} 节点", mapping.port))
                            .await?;
                    }
                }
            }
        }

        self.record_history(
            "select_node",
            &format!(":{}", mapping.port),
            true,
            started.elapsed().as_millis() as u64,
            &format!("端口 {} 切换节点 -> {}", mapping.port, node_name),
            None,
        );
        Ok(())
    }

    /// Dual-layer safe apply:
    /// 1. Snapshot backup of Script.js + clash-verge.yaml + config.json
    /// 2. Patch Script.js managed block (persists across Clash Verge updates/TUN toggles)
    /// 3. Patch runtime YAML -> write temp check file -> validate via `verge-mihomo -t`
    /// 4. Atomically replace `clash-verge.yaml` -> call Mihomo `PUT /configs?force=true`
    /// 5. Sync each enabled port's `PUT /proxies/PortPilot-{port}` selection
    /// 6. Auto-rollback on any failure!
    pub async fn apply_all(&self, reason: &str) -> Result<ApplyResult> {
        let started = Instant::now();
        let cfg = self.config.read().await.clone();
        let cv = self
            .cv_paths
            .read()
            .await
            .clone()
            .ok_or_else(|| PortPilotError::ClashVergeNotFound("尚未发现 Clash Verge Rev 目录".into()))?;
        let client = self.get_client().await?;

        // Check for external port conflicts on enabled ports before applying
        let os_listeners = scan_listening_tcp_ports();
        let mut warnings = Vec::new();
        for p in cfg.ports.iter().filter(|p| p.enabled) {
            if let Some(owner) = os_listeners.get(&p.port) {
                if !is_mihomo_process(&owner.process_name) {
                    return Err(PortPilotError::InvalidInput(format!(
                        "端口 {} 已被外部进程 {} (PID {}) 占用，无法开启",
                        p.port, owner.process_name, owner.pid
                    )));
                }
            }
        }

        // 1. Create automatic backup snapshot
        let backup = self.storage.create_backup(
            reason,
            &cfg,
            Some(&cv.script_js),
            Some(&cv.runtime_yaml),
            cfg.settings.max_backups,
        )?;

        let orig_script = fs::read_to_string(&cv.script_js).unwrap_or_default();
        let orig_runtime_yaml = fs::read_to_string(&cv.runtime_yaml).map_err(|e| {
            PortPilotError::ClashVergeNotFound(format!(
                "无法读取 {}: {}",
                cv.runtime_yaml.display(),
                e
            ))
        })?;

        // 2. Generate patched Script.js & runtime YAML
        let patched_script = patch_script_js(
            &orig_script,
            &cfg.ports,
            &cfg.settings.tun_compat,
            cfg.settings.hide_groups_in_clash_verge,
        )?;
        let patched_yaml = patch_runtime_yaml(
            &orig_runtime_yaml,
            &cfg.ports,
            &cfg.settings.tun_compat,
            cfg.settings.hide_groups_in_clash_verge,
        )?;

        // 3. Validate with verge-mihomo -t
        let check_yaml_path = cv.data_dir.join("clash-verge-portpilot-check.yaml");
        atomic_write(&check_yaml_path, patched_yaml.as_bytes())?;

        let validation_output = if let Some(mihomo_exe) = &cv.mihomo_exe {
            match validate_with_mihomo(mihomo_exe, &cv.data_dir, &check_yaml_path) {
                Ok(out) => {
                    let _ = fs::remove_file(&check_yaml_path);
                    out
                }
                Err(e) => {
                    let _ = fs::remove_file(&check_yaml_path);
                    self.record_history(
                        "apply_all",
                        "mihomo",
                        false,
                        started.elapsed().as_millis() as u64,
                        &format!("配置预检未通过 ({})", reason),
                        Some(e.to_string()),
                    );
                    return Err(e);
                }
            }
        } else {
            let _ = fs::remove_file(&check_yaml_path);
            warnings.push("未找到 verge-mihomo.exe，已跳过 -t 离线预检".to_string());
            "skipped (verge-mihomo.exe not found)".to_string()
        };

        // 4. Write Script.js & clash-verge.yaml and hot-reload Mihomo via inline YAML payload
        // (avoids Clash Verge Rev Service Mode SAFE_PATHS restriction on file paths).
        let apply_res: Result<()> = async {
            atomic_write(&cv.script_js, patched_script.as_bytes())?;
            atomic_write(&cv.runtime_yaml, patched_yaml.as_bytes())?;
            client.reload_config_payload(&patched_yaml).await?;
            Ok(())
        }
        .await;

        if let Err(err) = apply_res {
            tracing::error!(error = %err, backup_id = %backup.id, "Apply failed; rolling back");
            let _ = atomic_write(&cv.script_js, orig_script.as_bytes());
            let _ = atomic_write(&cv.runtime_yaml, orig_runtime_yaml.as_bytes());
            let _ = client.reload_config_payload(&orig_runtime_yaml).await;
            self.record_history(
                "apply_all",
                "mihomo",
                false,
                started.elapsed().as_millis() as u64,
                &format!("应用失败并已自动回滚 ({})", reason),
                Some(err.to_string()),
            );
            return Err(err);
        }

        // 5. Explicitly select each enabled port's node so store-selected cache doesn't override
        for p in cfg
            .ports
            .iter()
            .filter(|p| p.enabled && p.route_mode == PortRouteMode::FixedNode)
        {
            if !p.selected_node.is_empty() {
                if let Err(e) = client.select_proxy(&p.group_name(), &p.selected_node).await {
                    warnings.push(format!("端口 {} 节点同步警告: {}", p.port, e));
                }
            }
        }

        let enabled_ports = cfg.ports.iter().filter(|p| p.enabled).count();
        self.record_history(
            "apply_all",
            "mihomo",
            true,
            started.elapsed().as_millis() as u64,
            &format!("已同步 {} 个启用端口 ({})", enabled_ports, reason),
            None,
        );

        Ok(ApplyResult {
            applied: true,
            rolled_back: false,
            backup_id: Some(backup.id),
            validation_output,
            enabled_ports,
            warnings,
        })
    }

    pub async fn test_port_node(&self, id: &str) -> Result<SpeedtestResult> {
        let (port_num, node_name, url, timeout) = {
            let cfg = self.config.read().await;
            let p = cfg
                .ports
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| PortPilotError::NotFound(format!("未找到端口: {}", id)))?;
            (
                p.port,
                p.selected_node.clone(),
                cfg.settings.speedtest_url.clone(),
                cfg.settings.speedtest_timeout_ms,
            )
        };

        if node_name.is_empty() || node_name == "DIRECT" || node_name == "REJECT" {
            return Ok(SpeedtestResult {
                target: node_name,
                kind: "node".to_string(),
                delay_ms: Some(0),
                success: true,
                error: None,
            });
        }

        let client = self.get_client().await?;
        let started = Instant::now();
        let res = match client.test_proxy_delay(&node_name, &url, timeout).await {
            Ok(ms) => {
                let mut cfg = self.config.write().await;
                if let Some(p) = cfg.ports.iter_mut().find(|p| p.id == id) {
                    p.last_delay_ms = Some(ms);
                    p.last_tested_at = Some(Local::now().to_rfc3339());
                }
                let _ = self.storage.save_config(&cfg);
                SpeedtestResult {
                    target: node_name.clone(),
                    kind: "node".to_string(),
                    delay_ms: Some(ms),
                    success: true,
                    error: None,
                }
            }
            Err(e) => SpeedtestResult {
                target: node_name.clone(),
                kind: "node".to_string(),
                delay_ms: None,
                success: false,
                error: Some(e.to_string()),
            },
        };

        self.record_history(
            "speedtest_node",
            &format!(":{} / {}", port_num, node_name),
            res.success,
            started.elapsed().as_millis() as u64,
            &match res.delay_ms {
                Some(ms) => format!("节点 {} 延迟 {} ms", node_name, ms),
                None => format!("节点 {} 测速超时或失败", node_name),
            },
            res.error.clone(),
        );
        Ok(res)
    }

    pub async fn test_port_connectivity(&self, id: &str) -> Result<PortConnectivityCheck> {
        let (mapping, url, timeout) = {
            let cfg = self.config.read().await;
            let p = cfg
                .ports
                .iter()
                .find(|p| p.id == id)
                .cloned()
                .ok_or_else(|| PortPilotError::NotFound(format!("未找到端口: {}", id)))?;
            (
                p,
                cfg.settings.speedtest_url.clone(),
                cfg.settings.speedtest_timeout_ms,
            )
        };

        let started = Instant::now();
        let check = test_port_e2e(&mapping, &url, timeout).await;
        if let Some(ms) = check.delay_ms {
            let mut cfg = self.config.write().await;
            if let Some(p) = cfg.ports.iter_mut().find(|p| p.id == id) {
                p.last_delay_ms = Some(ms);
                p.last_tested_at = Some(Local::now().to_rfc3339());
            }
            let _ = self.storage.save_config(&cfg);
        }

        self.record_history(
            "test_port_e2e",
            &format!(":{}", mapping.port),
            check.reachable,
            started.elapsed().as_millis() as u64,
            &if check.reachable {
                format!(
                    "端到端代理端口 :{} 连通 ({} ms, HTTP {})",
                    mapping.port,
                    check.delay_ms.unwrap_or(0),
                    check.http_status.unwrap_or(0)
                )
            } else {
                format!("端到端代理端口 :{} 不可达", mapping.port)
            },
            check.error.clone(),
        );
        Ok(check)
    }

    pub async fn test_all_nodes(&self) -> Result<Vec<SpeedtestResult>> {
        let started = Instant::now();
        let client = self.get_client().await?;
        let (url, timeout) = {
            let cfg = self.config.read().await;
            (cfg.settings.speedtest_url.clone(), cfg.settings.speedtest_timeout_ms)
        };
        let proxies = client.list_proxies().await?;
        let names: Vec<String> = proxies
            .into_iter()
            .filter(|p| !p.is_group && p.name != "DIRECT" && p.name != "REJECT")
            .map(|p| p.name)
            .collect();

        let results = test_nodes_batch(client, names, url, timeout, 8).await;
        let ok_count = results.iter().filter(|r| r.success).count();

        // Update cached last_delay_ms on matching ports
        {
            let mut cfg = self.config.write().await;
            let delay_map: HashMap<&str, u32> = results
                .iter()
                .filter_map(|r| r.delay_ms.map(|ms| (r.target.as_str(), ms)))
                .collect();
            let now = Local::now().to_rfc3339();
            for p in &mut cfg.ports {
                if let Some(&ms) = delay_map.get(p.selected_node.as_str()) {
                    p.last_delay_ms = Some(ms);
                    p.last_tested_at = Some(now.clone());
                }
            }
            let _ = self.storage.save_config(&cfg);
        }

        self.record_history(
            "speedtest_all",
            "all_nodes",
            true,
            started.elapsed().as_millis() as u64,
            &format!("批量测速完成: {}/{} 可用", ok_count, results.len()),
            None,
        );
        Ok(results)
    }

    pub async fn get_connections(&self) -> Result<ConnectionsSnapshot> {
        self.get_client().await?.get_connections().await
    }

    pub async fn close_connection(&self, conn_id: &str) -> Result<()> {
        self.get_client().await?.close_connection(conn_id).await
    }

    pub async fn close_port_connections(&self, port: u16) -> Result<usize> {
        let client = self.get_client().await?;
        let snap = client.get_connections().await?;
        let inbound_name = format!("portpilot-{}", port);
        let port_str = port.to_string();
        let mut closed = 0usize;
        for c in snap.connections {
            if c.metadata.inbound_name == inbound_name || c.metadata.inbound_port == port_str {
                if client.close_connection(&c.id).await.is_ok() {
                    closed += 1;
                }
            }
        }
        Ok(closed)
    }

    pub async fn get_rules(&self) -> Result<Vec<RuleEntry>> {
        self.get_client().await?.get_rules().await
    }

    pub async fn get_tun_diagnostics(&self) -> Result<TunDiagnostics> {
        let client = self.get_client().await?;
        let live_cfg = client.get_configs().await?;
        let cfg = self.config.read().await.clone();
        let cv = self.cv_paths.read().await.clone();

        let service_pipe_active = client.transport().clash_verge_mode() == "Service";
        let (script_present, runtime_yaml_raw) = if let Some(cv) = cv {
            let script = fs::read_to_string(&cv.script_js).unwrap_or_default();
            let yaml = fs::read_to_string(&cv.runtime_yaml).ok();
            (has_managed_block(&script), yaml)
        } else {
            (false, None)
        };

        Ok(analyze_tun_compatibility(
            &live_cfg,
            &cfg.ports,
            service_pipe_active,
            script_present,
            runtime_yaml_raw.as_deref(),
        ))
    }

    pub async fn update_tun_compat(&self, opts: TunCompatOptions) -> Result<ApplyResult> {
        {
            let mut cfg = self.config.write().await;
            cfg.settings.tun_compat = opts;
            self.storage.save_config(&cfg)?;
        }
        self.apply_all("更新 TUN 兼容策略").await
    }

    pub async fn list_backups(&self) -> Result<Vec<BackupSnapshotMeta>> {
        self.storage.list_backups()
    }

    pub async fn create_manual_backup(&self, reason: &str) -> Result<BackupSnapshotMeta> {
        let cfg = self.config.read().await.clone();
        let cv = self.cv_paths.read().await.clone();
        let meta = self.storage.create_backup(
            if reason.trim().is_empty() {
                "手动创建快照"
            } else {
                reason
            },
            &cfg,
            cv.as_ref().map(|c| c.script_js.as_path()),
            cv.as_ref().map(|c| c.runtime_yaml.as_path()),
            cfg.settings.max_backups,
        )?;
        self.record_history(
            "create_backup",
            &meta.id,
            true,
            0,
            &format!("已创建备份快照 {}", meta.id),
            Some(meta.reason.clone()),
        );
        Ok(meta)
    }

    pub async fn rollback_backup(&self, backup_id: &str) -> Result<ApplyResult> {
        let started = Instant::now();
        let dir = self.storage.backup_dir(backup_id)?;
        let cv = self
            .cv_paths
            .read()
            .await
            .clone()
            .ok_or_else(|| PortPilotError::ClashVergeNotFound("尚未发现 Clash Verge Rev 目录".into()))?;
        let client = self.get_client().await?;

        // Snapshot current state before rolling back
        let current_cfg = self.config.read().await.clone();
        let pre_backup = self.storage.create_backup(
            &format!("回滚至 {} 前自动备份", backup_id),
            &current_cfg,
            Some(&cv.script_js),
            Some(&cv.runtime_yaml),
            current_cfg.settings.max_backups,
        )?;

        let script_bak = dir.join("Script.js.bak");
        let yaml_bak = dir.join("clash-verge.yaml.bak");
        let cfg_bak = dir.join("config.json.bak");

        if script_bak.exists() {
            let bytes = fs::read(&script_bak)?;
            atomic_write(&cv.script_js, &bytes)?;
        }
        if yaml_bak.exists() {
            let yaml_str = fs::read_to_string(&yaml_bak)?;
            atomic_write(&cv.runtime_yaml, yaml_str.as_bytes())?;
            client.reload_config_payload(&yaml_str).await?;
        }
        if cfg_bak.exists() {
            let raw = fs::read_to_string(&cfg_bak)?;
            let restored: AppConfig = serde_json::from_str(&raw)?;
            self.storage.save_config(&restored)?;
            *self.config.write().await = restored;
        }

        let enabled_ports = self
            .config
            .read()
            .await
            .ports
            .iter()
            .filter(|p| p.enabled)
            .count();

        self.record_history(
            "rollback_backup",
            backup_id,
            true,
            started.elapsed().as_millis() as u64,
            &format!("已回滚至快照 {}", backup_id),
            Some(format!("回滚前已自动备份: {}", pre_backup.id)),
        );

        Ok(ApplyResult {
            applied: true,
            rolled_back: true,
            backup_id: Some(pre_backup.id),
            validation_output: "restored from snapshot".to_string(),
            enabled_ports,
            warnings: Vec::new(),
        })
    }

    pub async fn delete_backup(&self, backup_id: &str) -> Result<()> {
        self.storage.delete_backup(backup_id)
    }

    /// Cleanly removes ALL PortPilot managed injections from Clash Verge Rev's Script.js
    /// and runtime YAML, reloads Mihomo, and disables all local ports in PortPilot config.
    pub async fn clean_all_injections(&self) -> Result<ApplyResult> {
        let started = Instant::now();
        let cv = self
            .cv_paths
            .read()
            .await
            .clone()
            .ok_or_else(|| PortPilotError::ClashVergeNotFound("尚未发现 Clash Verge Rev 目录".into()))?;
        let client = self.get_client().await?;

        let cfg = self.config.read().await.clone();
        let backup = self.storage.create_backup(
            "一键清理全部 PortPilot 注入前备份",
            &cfg,
            Some(&cv.script_js),
            Some(&cv.runtime_yaml),
            cfg.settings.max_backups,
        )?;

        if cv.script_js.exists() {
            let orig = fs::read_to_string(&cv.script_js)?;
            let cleaned = strip_managed_block(&orig);
            atomic_write(&cv.script_js, cleaned.as_bytes())?;
        }

        if cv.runtime_yaml.exists() {
            let orig = fs::read_to_string(&cv.runtime_yaml)?;
            let cleaned_yaml =
                patch_runtime_yaml(&orig, &[], &TunCompatOptions::default(), true)?;
            atomic_write(&cv.runtime_yaml, cleaned_yaml.as_bytes())?;
            client.reload_config_payload(&cleaned_yaml).await?;
        }

        {
            let mut cfg_w = self.config.write().await;
            for p in &mut cfg_w.ports {
                p.enabled = false;
            }
            self.storage.save_config(&cfg_w)?;
        }

        self.record_history(
            "clean_all_injections",
            "clash-verge",
            true,
            started.elapsed().as_millis() as u64,
            "已清除 Clash Verge Rev 中的全部 PortPilot 注入并停用所有映射端口",
            Some(format!("已创建备份: {}", backup.id)),
        );

        Ok(ApplyResult {
            applied: true,
            rolled_back: false,
            backup_id: Some(backup.id),
            validation_output: "cleaned".to_string(),
            enabled_ports: 0,
            warnings: Vec::new(),
        })
    }

    pub async fn get_settings(&self) -> AppSettings {
        self.config.read().await.settings.clone()
    }

    pub async fn update_settings(&self, settings: AppSettings) -> Result<CoreStatus> {
        {
            let mut cfg = self.config.write().await;
            cfg.settings = settings;
            self.storage.save_config(&cfg)?;
        }
        let _ = self.reconnect().await;
        Ok(self.core_status.read().await.clone())
    }

    pub async fn export_config_json(&self) -> Result<String> {
        let cfg = self.config.read().await.clone();
        Ok(serde_json::to_string_pretty(&cfg)?)
    }

    pub async fn import_config_json(&self, raw_json: &str) -> Result<AppConfig> {
        let imported: AppConfig = serde_json::from_str(raw_json)?;
        self.storage.save_config(&imported)?;
        *self.config.write().await = imported.clone();
        self.record_history(
            "import_config",
            "config.json",
            true,
            0,
            &format!("已导入配置 ({} 个端口)", imported.ports.len()),
            None,
        );
        Ok(imported)
    }

    pub fn get_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        self.storage.read_history(limit)
    }

    pub fn clear_history(&self) -> Result<()> {
        self.storage.clear_history()
    }

    pub fn get_app_logs(&self, max_lines: usize) -> Result<Vec<String>> {
        self.storage.read_app_logs(max_lines)
    }

    fn record_history(
        &self,
        action: &str,
        target: &str,
        success: bool,
        duration_ms: u64,
        summary: &str,
        details: Option<String>,
    ) {
        let entry = HistoryEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: Local::now().to_rfc3339(),
            action: action.to_string(),
            target: target.to_string(),
            success,
            duration_ms,
            summary: summary.to_string(),
            details,
        };
        let _ = self.storage.append_history(&entry);
    }

    async fn adopt_existing_ports_if_empty(
        &self,
        cv: &ClashVergePaths,
        client: Option<&MihomoClient>,
    ) {
        if !self.config.read().await.ports.is_empty() {
            return;
        }
        let Ok(script) = fs::read_to_string(&cv.script_js) else {
            return;
        };
        let (mut adopted, tun_opts) = parse_ports_from_script_js(&script);
        if adopted.is_empty() {
            return;
        }

        // Prefer live selected node from Mihomo if connected
        if let Some(c) = client {
            if let Ok(proxies) = c.list_proxies().await {
                let live_map: HashMap<String, Option<String>> = proxies
                    .into_iter()
                    .filter(|p| p.name.starts_with("PortPilot-"))
                    .map(|p| (p.name, p.now))
                    .collect();
                for p in &mut adopted {
                    if p.route_mode == PortRouteMode::FixedNode {
                        if let Some(Some(live_now)) = live_map.get(&p.group_name()) {
                            if !live_now.is_empty() {
                                p.selected_node = live_now.clone();
                            }
                        }
                    }
                }
            }
        }

        let count = adopted.len();
        let port_list: Vec<String> = adopted.iter().map(|p| p.port.to_string()).collect();
        {
            let mut cfg = self.config.write().await;
            if !cfg.ports.is_empty() {
                return;
            }
            cfg.ports = adopted;
            if let Some(opts) = tun_opts {
                cfg.settings.tun_compat = opts;
            }
            let _ = self.storage.save_config(&cfg);
        }

        tracing::info!(count, ports = ?port_list, "Adopted existing PortPilot ports from Clash Verge Script.js");
        self.record_history(
            "adopt_existing_ports",
            "Script.js",
            true,
            0,
            &format!("已从 Clash Verge Rev 托管脚本自动接管 {} 个运行中端口 ({})", count, port_list.join(", ")),
            None,
        );
    }
}
