use crate::clash_verge::{discover_verge_mihomo_pipes, ParsedControllerHints};
use crate::error::{PortPilotError, Result};
use crate::models::{
    AppSettings, ConnectionsSnapshot, ControllerMode, CoreLogEvent, ProxyNodeInfo, RuleEntry,
    TrafficTick,
};
use bytes::Bytes;
use futures_util::StreamExt;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub enum MihomoTransport {
    NamedPipe(String),
    Tcp { addr: String, secret: Option<String> },
}

impl MihomoTransport {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::NamedPipe(_) => "named_pipe",
            Self::Tcp { .. } => "tcp",
        }
    }

    pub fn endpoint_label(&self) -> String {
        match self {
            Self::NamedPipe(p) => p.clone(),
            Self::Tcp { addr, .. } => format!("http://{}", addr),
        }
    }

    pub fn clash_verge_mode(&self) -> &'static str {
        match self {
            Self::NamedPipe(p) => {
                let lower = p.to_ascii_lowercase();
                if lower.contains("production") || lower.contains("service") {
                    "Service"
                } else if lower.contains("sidecar") {
                    "Sidecar"
                } else {
                    "NamedPipe"
                }
            }
            Self::Tcp { .. } => "TCP",
        }
    }

    pub fn secret(&self) -> Option<&str> {
        match self {
            Self::NamedPipe(_) => None,
            Self::Tcp { secret, .. } => secret.as_deref(),
        }
    }
}

enum PipeOrTcp {
    Pipe(NamedPipeClient),
    Tcp(TcpStream),
}

impl AsyncRead for PipeOrTcp {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Pipe(p) => Pin::new(p).poll_read(cx, buf),
            Self::Tcp(t) => Pin::new(t).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for PipeOrTcp {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Pipe(p) => Pin::new(p).poll_write(cx, buf),
            Self::Tcp(t) => Pin::new(t).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Pipe(p) => Pin::new(p).poll_flush(cx),
            Self::Tcp(t) => Pin::new(t).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Pipe(p) => Pin::new(p).poll_shutdown(cx),
            Self::Tcp(t) => Pin::new(t).poll_shutdown(cx),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MihomoClient {
    transport: MihomoTransport,
}

impl MihomoClient {
    pub fn new(transport: MihomoTransport) -> Self {
        Self { transport }
    }

    pub fn transport(&self) -> &MihomoTransport {
        &self.transport
    }

    /// Auto-discovers the active Mihomo controller (Named Pipe first, then TCP fallback).
    pub async fn discover(
        settings: &AppSettings,
        hints: &ParsedControllerHints,
    ) -> Result<(Self, String)> {
        let mut candidates: Vec<MihomoTransport> = Vec::new();

        match settings.controller_mode {
            ControllerMode::NamedPipe => {
                if let Some(p) = &settings.custom_pipe_name {
                    if !p.trim().is_empty() {
                        candidates.push(MihomoTransport::NamedPipe(normalize_pipe_name(p)));
                    }
                }
            }
            ControllerMode::Tcp => {
                if let Some(addr) = &settings.custom_tcp_addr {
                    if !addr.trim().is_empty() {
                        candidates.push(MihomoTransport::Tcp {
                            addr: normalize_tcp_addr(addr),
                            secret: settings.custom_secret.clone().or_else(|| hints.secret.clone()),
                        });
                    }
                }
            }
            ControllerMode::Auto => {
                // 1. Live scanned verge-mihomo pipes (production service mode > sidecar mode)
                for pipe in discover_verge_mihomo_pipes() {
                    candidates.push(MihomoTransport::NamedPipe(pipe));
                }
                // 2. Hint pipe from clash-verge.yaml / config.yaml
                if let Some(p) = &hints.pipe_path {
                    let norm = normalize_pipe_name(p);
                    if !candidates.iter().any(|c| matches!(c, MihomoTransport::NamedPipe(x) if x.eq_ignore_ascii_case(&norm))) {
                        candidates.push(MihomoTransport::NamedPipe(norm));
                    }
                }
                // 3. Hint TCP controller from config.yaml
                if let Some(addr) = &hints.tcp_addr {
                    candidates.push(MihomoTransport::Tcp {
                        addr: normalize_tcp_addr(addr),
                        secret: settings.custom_secret.clone().or_else(|| hints.secret.clone()),
                    });
                }
                // 4. Default Clash Verge TCP port fallback
                candidates.push(MihomoTransport::Tcp {
                    addr: "127.0.0.1:9097".to_string(),
                    secret: settings.custom_secret.clone().or_else(|| hints.secret.clone()),
                });
            }
        }

        let mut errors = Vec::new();
        for transport in candidates {
            let client = Self::new(transport.clone());
            match tokio::time::timeout(std::time::Duration::from_secs(2), client.get_version()).await
            {
                Ok(Ok(ver)) => return Ok((client, ver)),
                Ok(Err(e)) => errors.push(format!("{}: {}", transport.endpoint_label(), e)),
                Err(_) => errors.push(format!("{}: timeout", transport.endpoint_label())),
            }
        }

        Err(PortPilotError::Mihomo(format!(
            "无法连接到 Clash Verge Rev / Mihomo 内核，请确认 Clash Verge Rev 正在运行。尝试记录: {}",
            errors.join(" | ")
        )))
    }

    async fn connect(&self) -> Result<PipeOrTcp> {
        match &self.transport {
            MihomoTransport::NamedPipe(pipe_path) => {
                let mut attempts = 0;
                loop {
                    match ClientOptions::new().open(pipe_path) {
                        Ok(client) => return Ok(PipeOrTcp::Pipe(client)),
                        Err(e) if e.raw_os_error() == Some(231) && attempts < 10 => {
                            // ERROR_PIPE_BUSY (231): wait briefly and retry
                            attempts += 1;
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        }
                        Err(e) => {
                            return Err(PortPilotError::Mihomo(format!(
                                "打开管道 {} 失败: {}",
                                pipe_path, e
                            )));
                        }
                    }
                }
            }
            MihomoTransport::Tcp { addr, .. } => {
                let stream = TcpStream::connect(addr).await.map_err(|e| {
                    PortPilotError::Mihomo(format!("连接 TCP {} 失败: {}", addr, e))
                })?;
                Ok(PipeOrTcp::Tcp(stream))
            }
        }
    }

    async fn request_raw(
        &self,
        method: Method,
        path_and_query: &str,
        body_json: Option<String>,
    ) -> Result<(StatusCode, Bytes)> {
        let stream = self.connect().await?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| PortPilotError::Mihomo(format!("HTTP 握手失败: {}", e)))?;

        tokio::spawn(async move {
            let _ = conn.await;
        });

        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header("Host", "localhost")
            .header("Connection", "close");

        if let Some(secret) = self.transport.secret() {
            if !secret.is_empty() {
                builder = builder.header("Authorization", format!("Bearer {}", secret));
            }
        }

        let body = if let Some(json) = body_json {
            builder = builder.header("Content-Type", "application/json");
            Full::new(Bytes::from(json))
        } else {
            Full::new(Bytes::new())
        };

        let req = builder
            .body(body)
            .map_err(|e| PortPilotError::Mihomo(format!("构建请求失败: {}", e)))?;

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| PortPilotError::Mihomo(format!("请求 {} 失败: {}", path_and_query, e)))?;

        let status = resp.status();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| PortPilotError::Mihomo(format!("读取响应失败: {}", e)))?
            .to_bytes();

        Ok((status, bytes))
    }

    pub async fn get_version(&self) -> Result<String> {
        let (status, bytes) = self.request_raw(Method::GET, "/version", None).await?;
        if !status.is_success() {
            return Err(PortPilotError::Mihomo(format!("/version 返回 {}", status)));
        }
        let val: Value = serde_json::from_slice(&bytes)?;
        Ok(val
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string())
    }

    pub async fn get_configs(&self) -> Result<Value> {
        let (status, bytes) = self.request_raw(Method::GET, "/configs", None).await?;
        if !status.is_success() {
            return Err(PortPilotError::Mihomo(format!("/configs 返回 {}", status)));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn reload_config_path(&self, config_path: &str) -> Result<()> {
        let payload = serde_json::json!({ "path": config_path }).to_string();
        let (status, bytes) = self
            .request_raw(Method::PUT, "/configs?force=true", Some(payload))
            .await?;
        if !status.is_success() {
            let body = String::from_utf8_lossy(&bytes);
            return Err(PortPilotError::Mihomo(format!(
                "重载配置失败 ({}): {}",
                status, body
            )));
        }
        Ok(())
    }

    /// Reloads Mihomo config using inline YAML `payload`, which bypasses Service Mode `SAFE_PATHS`
    /// path restrictions while still preserving full config validation & hot-reload semantics.
    pub async fn reload_config_payload(&self, yaml_content: &str) -> Result<()> {
        let body = serde_json::json!({ "path": "", "payload": yaml_content }).to_string();
        let (status, bytes) = self
            .request_raw(Method::PUT, "/configs?force=true", Some(body))
            .await?;
        if !status.is_success() {
            let err_body = String::from_utf8_lossy(&bytes);
            return Err(PortPilotError::Mihomo(format!(
                "重载配置失败 ({}): {}",
                status, err_body
            )));
        }
        Ok(())
    }

    pub async fn get_proxies_raw(&self) -> Result<Value> {
        let (status, bytes) = self.request_raw(Method::GET, "/proxies", None).await?;
        if !status.is_success() {
            return Err(PortPilotError::Mihomo(format!("/proxies 返回 {}", status)));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn list_proxies(&self) -> Result<Vec<ProxyNodeInfo>> {
        let raw = self.get_proxies_raw().await?;
        let mut nodes = Vec::new();
        if let Some(map) = raw.get("proxies").and_then(|v| v.as_object()) {
            for (name, item) in map {
                let proxy_type = item
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string();
                let is_group = matches!(
                    proxy_type.as_str(),
                    "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay"
                );
                let udp = item.get("udp").and_then(|v| v.as_bool()).unwrap_or(false);
                let alive = item.get("alive").and_then(|v| v.as_bool()).unwrap_or(true);
                let hidden = item.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false);
                let now = item.get("now").and_then(|v| v.as_str()).map(|s| s.to_string());
                let delay_ms = item
                    .get("history")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|h| h.get("delay"))
                    .and_then(|d| d.as_u64())
                    .filter(|&d| d > 0)
                    .map(|d| d as u32);

                nodes.push(ProxyNodeInfo {
                    name: name.clone(),
                    proxy_type,
                    udp,
                    delay_ms,
                    alive,
                    is_group,
                    hidden,
                    now,
                });
            }
        }
        nodes.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(nodes)
    }

    pub async fn select_proxy(&self, group_name: &str, proxy_name: &str) -> Result<()> {
        let path = format!("/proxies/{}", urlencoding::encode(group_name));
        let body = serde_json::json!({ "name": proxy_name }).to_string();
        let (status, bytes) = self.request_raw(Method::PUT, &path, Some(body)).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes);
            return Err(PortPilotError::Mihomo(format!(
                "切换策略组 {} -> {} 失败 ({}): {}",
                group_name, proxy_name, status, msg
            )));
        }
        Ok(())
    }

    pub async fn test_proxy_delay(
        &self,
        proxy_name: &str,
        test_url: &str,
        timeout_ms: u32,
    ) -> Result<u32> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={}",
            urlencoding::encode(proxy_name),
            urlencoding::encode(test_url),
            timeout_ms
        );
        let (status, bytes) = self.request_raw(Method::GET, &path, None).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes);
            return Err(PortPilotError::Mihomo(format!(
                "节点 {} 测速失败 ({}): {}",
                proxy_name, status, msg
            )));
        }
        let val: Value = serde_json::from_slice(&bytes)?;
        let delay = val
            .get("delay")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| PortPilotError::Mihomo("测速响应缺少 delay 字段".to_string()))?;
        Ok(delay as u32)
    }

    pub async fn get_rules(&self) -> Result<Vec<RuleEntry>> {
        let (status, bytes) = self.request_raw(Method::GET, "/rules", None).await?;
        if !status.is_success() {
            return Err(PortPilotError::Mihomo(format!("/rules 返回 {}", status)));
        }
        let val: Value = serde_json::from_slice(&bytes)?;
        let mut rules = Vec::new();
        if let Some(arr) = val.get("rules").and_then(|v| v.as_array()) {
            for (i, r) in arr.iter().enumerate() {
                let extra = r.get("extra");
                rules.push(RuleEntry {
                    index: r
                        .get("index")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as usize)
                        .unwrap_or(i),
                    rule_type: r
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    payload: r
                        .get("payload")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    proxy: r
                        .get("proxy")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    hit_count: extra
                        .and_then(|e| e.get("hitCount"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    miss_count: extra
                        .and_then(|e| e.get("missCount"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    disabled: extra
                        .and_then(|e| e.get("disabled"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                });
            }
        }
        Ok(rules)
    }

    pub async fn get_connections(&self) -> Result<ConnectionsSnapshot> {
        let (status, bytes) = self.request_raw(Method::GET, "/connections", None).await?;
        if !status.is_success() {
            return Err(PortPilotError::Mihomo(format!(
                "/connections 返回 {}",
                status
            )));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn close_connection(&self, id: &str) -> Result<()> {
        let path = format!("/connections/{}", urlencoding::encode(id));
        let (status, bytes) = self.request_raw(Method::DELETE, &path, None).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes);
            return Err(PortPilotError::Mihomo(format!(
                "断开连接 {} 失败 ({}): {}",
                id, status, msg
            )));
        }
        Ok(())
    }

    pub async fn close_all_connections(&self) -> Result<()> {
        let (status, _) = self.request_raw(Method::DELETE, "/connections", None).await?;
        if !status.is_success() {
            return Err(PortPilotError::Mihomo(format!(
                "断开全部连接失败 ({})",
                status
            )));
        }
        Ok(())
    }

    async fn stream_ws_json<F>(
        &self,
        path_and_query: &str,
        cancel: CancellationToken,
        mut on_text: F,
    ) -> Result<()>
    where
        F: FnMut(String),
    {
        let stream = self.connect().await?;
        let mut req_builder = Request::builder()
            .uri(format!("ws://localhost{}", path_and_query))
            .header("Host", "localhost")
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", generate_key());

        if let Some(secret) = self.transport.secret() {
            if !secret.is_empty() {
                req_builder = req_builder.header("Authorization", format!("Bearer {}", secret));
            }
        }

        let req = req_builder
            .body(())
            .map_err(|e| PortPilotError::Mihomo(format!("WS 请求构造失败: {}", e)))?;

        let (mut ws, _) = tokio_tungstenite::client_async(req, stream)
            .await
            .map_err(|e| PortPilotError::Mihomo(format!("WS 握手失败 ({}): {}", path_and_query, e)))?;

        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = ws.close(None).await;
                    break;
                }
                msg = ws.next() => {
                    match msg {
                        Some(Ok(Message::Text(txt))) => on_text(txt.to_string()),
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Err(e)) => {
                            return Err(PortPilotError::Mihomo(format!("WS 流错误: {}", e)));
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn stream_traffic<F>(&self, cancel: CancellationToken, mut on_tick: F) -> Result<()>
    where
        F: FnMut(TrafficTick),
    {
        self.stream_ws_json("/traffic", cancel, |text| {
            if let Ok(tick) = serde_json::from_str::<TrafficTick>(&text) {
                on_tick(tick);
            }
        })
        .await
    }

    pub async fn stream_connections<F>(
        &self,
        cancel: CancellationToken,
        mut on_snapshot: F,
    ) -> Result<()>
    where
        F: FnMut(ConnectionsSnapshot),
    {
        self.stream_ws_json("/connections", cancel, |text| {
            if let Ok(snap) = serde_json::from_str::<ConnectionsSnapshot>(&text) {
                on_snapshot(snap);
            }
        })
        .await
    }

    pub async fn stream_logs<F>(
        &self,
        level: &str,
        cancel: CancellationToken,
        mut on_log: F,
    ) -> Result<()>
    where
        F: FnMut(CoreLogEvent),
    {
        let path = format!("/logs?level={}", urlencoding::encode(level));
        self.stream_ws_json(&path, cancel, |text| {
            if let Ok(ev) = serde_json::from_str::<CoreLogEvent>(&text) {
                on_log(ev);
            }
        })
        .await
    }
}

fn normalize_pipe_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(r"\\.\pipe\") {
        trimmed.to_string()
    } else {
        format!(r"\\.\pipe\{}", trimmed.trim_start_matches('\\'))
    }
}

fn normalize_tcp_addr(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    if let Some(port) = trimmed.strip_prefix(':') {
        format!("127.0.0.1:{}", port)
    } else {
        trimmed.to_string()
    }
}
