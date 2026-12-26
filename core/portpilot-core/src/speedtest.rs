use crate::mihomo_client::MihomoClient;
use crate::models::{PortConnectivityCheck, PortMapping, PortProtocol, SpeedtestResult};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// Tests a batch of Mihomo proxy nodes concurrently using `/proxies/{name}/delay`.
pub async fn test_nodes_batch(
    client: MihomoClient,
    node_names: Vec<String>,
    test_url: String,
    timeout_ms: u32,
    max_concurrency: usize,
) -> Vec<SpeedtestResult> {
    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut handles = Vec::with_capacity(node_names.len());

    for name in node_names {
        let client = client.clone();
        let url = test_url.clone();
        let sem = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            match client.test_proxy_delay(&name, &url, timeout_ms).await {
                Ok(ms) => SpeedtestResult {
                    target: name,
                    kind: "node".to_string(),
                    delay_ms: Some(ms),
                    success: true,
                    error: None,
                },
                Err(e) => SpeedtestResult {
                    target: name,
                    kind: "node".to_string(),
                    delay_ms: None,
                    success: false,
                    error: Some(e.to_string()),
                },
            }
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(r) = h.await {
            results.push(r);
        }
    }
    results
}

/// Performs a real end-to-end connectivity & latency probe THROUGH the local PortPilot proxy port
/// (e.g. `http://127.0.0.1:10001` or `socks5h://127.0.0.1:10001`) to verify that traffic actually
/// traverses the mapped port and reaches the upstream test URL.
pub async fn test_port_e2e(
    mapping: &PortMapping,
    test_url: &str,
    timeout_ms: u32,
) -> PortConnectivityCheck {
    let host = if mapping.listen == "0.0.0.0" || mapping.listen == "::" || mapping.listen.is_empty() {
        "127.0.0.1"
    } else {
        mapping.listen.as_str()
    };

    let scheme = match mapping.protocol {
        PortProtocol::Socks => "socks5h",
        PortProtocol::Http | PortProtocol::Mixed => "http",
    };

    let proxy_url = format!("{}://{}:{}", scheme, host, mapping.port);
    let mut proxy = match reqwest::Proxy::all(&proxy_url) {
        Ok(p) => p,
        Err(e) => {
            return PortConnectivityCheck {
                port: mapping.port,
                protocol: mapping.protocol.clone(),
                selected_node: mapping.selected_node.clone(),
                reachable: false,
                delay_ms: None,
                http_status: None,
                error: Some(format!("构造代理地址失败: {}", e)),
            };
        }
    };

    if let (Some(user), Some(pass)) = (&mapping.auth_username, &mapping.auth_password) {
        if !user.is_empty() && !pass.is_empty() {
            proxy = proxy.basic_auth(user, pass);
        }
    }

    let client = match reqwest::Client::builder()
        .proxy(proxy)
        .timeout(Duration::from_millis(timeout_ms.max(1000) as u64))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return PortConnectivityCheck {
                port: mapping.port,
                protocol: mapping.protocol.clone(),
                selected_node: mapping.selected_node.clone(),
                reachable: false,
                delay_ms: None,
                http_status: None,
                error: Some(format!("初始化探测客户端失败: {}", e)),
            };
        }
    };

    let start = Instant::now();
    match client.get(test_url).send().await {
        Ok(resp) => {
            let elapsed = start.elapsed().as_millis() as u32;
            let status = resp.status().as_u16();
            PortConnectivityCheck {
                port: mapping.port,
                protocol: mapping.protocol.clone(),
                selected_node: mapping.selected_node.clone(),
                reachable: status < 500,
                delay_ms: Some(elapsed),
                http_status: Some(status),
                error: None,
            }
        }
        Err(e) => PortConnectivityCheck {
            port: mapping.port,
            protocol: mapping.protocol.clone(),
            selected_node: mapping.selected_node.clone(),
            reachable: false,
            delay_ms: None,
            http_status: None,
            error: Some(e.to_string()),
        },
    }
}
