use crate::engine::PortPilotEngine;
use crate::models::*;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;
use tracing_appender::non_blocking::WorkerGuard;

pub type PortPilotEventCallback =
    Option<extern "C" fn(user_data: *mut c_void, event_json_utf8: *const c_char)>;

struct CallbackTarget {
    cb: PortPilotEventCallback,
    user_data: usize,
}

impl CallbackTarget {
    fn emit(&self, event: &StreamEvent) {
        if let Some(f) = self.cb {
            if let Ok(json) = serde_json::to_string(event) {
                if let Ok(cstr) = CString::new(json) {
                    f(self.user_data as *mut c_void, cstr.as_ptr());
                }
            }
        }
    }
}

pub struct PortPilotHandle {
    runtime: Runtime,
    engine: Arc<PortPilotEngine>,
    callback: Arc<CallbackTarget>,
    streams: Mutex<HashMap<String, CancellationToken>>,
    _log_guard: Option<WorkerGuard>,
}

static LOG_INIT: OnceLock<()> = OnceLock::new();

fn init_logging(logs_dir: &std::path::Path) -> Option<WorkerGuard> {
    let mut guard_out = None;
    LOG_INIT.get_or_init(|| {
        let file_appender = tracing_appender::rolling::daily(logs_dir, "portpilot.log");
        let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(non_blocking)
            .with_env_filter("portpilot_core=info,warn")
            .try_init();
        guard_out = Some(guard);
    });
    guard_out
}

#[no_mangle]
pub extern "C" fn pp_init(
    data_dir_utf8: *const c_char,
    cb: PortPilotEventCallback,
    user_data: *mut c_void,
) -> *mut PortPilotHandle {
    let data_dir = unsafe {
        if data_dir_utf8.is_null() {
            None
        } else {
            CStr::from_ptr(data_dir_utf8)
                .to_str()
                .ok()
                .map(|s| s.to_string())
        }
    };

    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .thread_name("portpilot-core")
        .build()
    else {
        return std::ptr::null_mut();
    };

    let engine = match runtime.block_on(PortPilotEngine::new(data_dir.as_deref())) {
        Ok(e) => e,
        Err(_) => return std::ptr::null_mut(),
    };

    let log_guard = init_logging(&engine.storage.logs_dir);
    tracing::info!(
        data_dir = %engine.storage.data_dir.display(),
        portable = engine.storage.portable_mode,
        "PortPilot core initialized"
    );

    let handle = Box::new(PortPilotHandle {
        runtime,
        engine,
        callback: Arc::new(CallbackTarget {
            cb,
            user_data: user_data as usize,
        }),
        streams: Mutex::new(HashMap::new()),
        _log_guard: log_guard,
    });
    Box::into_raw(handle)
}

#[no_mangle]
pub extern "C" fn pp_shutdown(handle: *mut PortPilotHandle) {
    if handle.is_null() {
        return;
    }
    let handle = unsafe { Box::from_raw(handle) };
    if let Ok(mut map) = handle.streams.lock() {
        for (_, tok) in map.drain() {
            tok.cancel();
        }
    }
    tracing::info!("PortPilot core shutting down cleanly (verge-mihomo untouched)");
    handle.runtime.shutdown_timeout(std::time::Duration::from_millis(400));
}

#[no_mangle]
pub extern "C" fn pp_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

fn to_c_json<T: Serialize>(resp: FfiResponse<T>) -> *mut c_char {
    let json = serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_string());
    CString::new(json)
        .unwrap_or_else(|_| CString::new(r#"{"ok":false,"error":"nul byte"}"#).unwrap())
        .into_raw()
}

#[no_mangle]
pub extern "C" fn pp_invoke_json(
    handle: *mut PortPilotHandle,
    action_utf8: *const c_char,
    payload_json_utf8: *const c_char,
) -> *mut c_char {
    if handle.is_null() || action_utf8.is_null() {
        return to_c_json::<Value>(FfiResponse::err("invalid handle or action"));
    }
    let handle = unsafe { &*handle };
    let action = match unsafe { CStr::from_ptr(action_utf8) }.to_str() {
        Ok(s) => s,
        Err(_) => return to_c_json::<Value>(FfiResponse::err("invalid utf8 action")),
    };
    let payload_str = if payload_json_utf8.is_null() {
        "{}"
    } else {
        unsafe { CStr::from_ptr(payload_json_utf8) }
            .to_str()
            .unwrap_or("{}")
    };
    let payload: Value = serde_json::from_str(payload_str).unwrap_or(Value::Null);

    let engine = handle.engine.clone();
    let result: crate::error::Result<Value> = handle.runtime.block_on(async move {
        dispatch_action(&engine, action, payload).await
    });

    match result {
        Ok(v) => to_c_json(FfiResponse::success(v)),
        Err(e) => to_c_json::<Value>(FfiResponse::err(e.to_string())),
    }
}

async fn dispatch_action(
    engine: &PortPilotEngine,
    action: &str,
    payload: Value,
) -> crate::error::Result<Value> {
    match action {
        "get_dashboard" => Ok(serde_json::to_value(engine.get_dashboard().await?)?),
        "reconnect" => Ok(serde_json::to_value(engine.reconnect().await?)?),
        "list_proxies" => Ok(serde_json::to_value(engine.list_proxies().await?)?),
        "next_available_port" => Ok(serde_json::json!({ "port": engine.next_available_port().await })),
        "upsert_port" => {
            let apply_now = payload
                .get("apply_now")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let mapping_val = payload.get("mapping").cloned().unwrap_or(payload);
            let mapping: PortMapping = serde_json::from_value(mapping_val)?;
            Ok(serde_json::to_value(
                engine.upsert_port(mapping, apply_now).await?,
            )?)
        }
        "batch_create_ports" => {
            let req: BatchPortCreateRequest = serde_json::from_value(payload)?;
            Ok(serde_json::to_value(engine.batch_create_ports(req).await?)?)
        }
        "delete_port" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            engine.delete_port(id).await?;
            Ok(serde_json::json!({ "deleted": true }))
        }
        "toggle_port" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let enabled = payload
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok(serde_json::to_value(engine.toggle_port(id, enabled).await?)?)
        }
        "select_port_node" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let node = payload
                .get("node")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let route_mode = payload
                .get("route_mode")
                .and_then(|v| serde_json::from_value::<PortRouteMode>(v.clone()).ok());
            engine.select_port_node(id, node, route_mode).await?;
            Ok(serde_json::json!({ "selected": node }))
        }
        "apply_all" => {
            let reason = payload
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("手动同步应用");
            Ok(serde_json::to_value(engine.apply_all(reason).await?)?)
        }
        "test_port_node" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            Ok(serde_json::to_value(engine.test_port_node(id).await?)?)
        }
        "test_port_e2e" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            Ok(serde_json::to_value(
                engine.test_port_connectivity(id).await?,
            )?)
        }
        "test_all_nodes" => Ok(serde_json::to_value(engine.test_all_nodes().await?)?),
        "get_connections" => Ok(serde_json::to_value(engine.get_connections().await?)?),
        "close_connection" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            engine.close_connection(id).await?;
            Ok(serde_json::json!({ "closed": true }))
        }
        "close_port_connections" => {
            let port = payload
                .get("port")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u16;
            let count = engine.close_port_connections(port).await?;
            Ok(serde_json::json!({ "closed_count": count }))
        }
        "get_rules" => Ok(serde_json::to_value(engine.get_rules().await?)?),
        "get_tun_diagnostics" => Ok(serde_json::to_value(engine.get_tun_diagnostics().await?)?),
        "update_tun_compat" => {
            let opts: TunCompatOptions = serde_json::from_value(payload)?;
            Ok(serde_json::to_value(engine.update_tun_compat(opts).await?)?)
        }
        "list_backups" => Ok(serde_json::to_value(engine.list_backups().await?)?),
        "create_backup" => {
            let reason = payload
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("手动创建快照");
            Ok(serde_json::to_value(
                engine.create_manual_backup(reason).await?,
            )?)
        }
        "rollback_backup" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            Ok(serde_json::to_value(engine.rollback_backup(id).await?)?)
        }
        "delete_backup" => {
            let id = payload
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            engine.delete_backup(id).await?;
            Ok(serde_json::json!({ "deleted": true }))
        }
        "clean_all_injections" => Ok(serde_json::to_value(engine.clean_all_injections().await?)?),
        "get_settings" => Ok(serde_json::to_value(engine.get_settings().await)?),
        "update_settings" => {
            let settings: AppSettings = serde_json::from_value(payload)?;
            Ok(serde_json::to_value(engine.update_settings(settings).await?)?)
        }
        "export_config_json" => {
            let json = engine.export_config_json().await?;
            Ok(serde_json::json!({ "json": json }))
        }
        "import_config_json" => {
            let raw = payload
                .get("json")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            Ok(serde_json::to_value(engine.import_config_json(raw).await?)?)
        }
        "get_history" => {
            let limit = payload
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(200) as usize;
            Ok(serde_json::to_value(engine.get_history(limit)?)?)
        }
        "clear_history" => {
            engine.clear_history()?;
            Ok(serde_json::json!({ "cleared": true }))
        }
        "get_app_logs" => {
            let max_lines = payload
                .get("max_lines")
                .and_then(|v| v.as_u64())
                .unwrap_or(300) as usize;
            Ok(serde_json::to_value(engine.get_app_logs(max_lines)?)?)
        }
        _ => Err(crate::error::PortPilotError::InvalidInput(format!(
            "未知操作: {}",
            action
        ))),
    }
}

#[no_mangle]
pub extern "C" fn pp_start_stream(
    handle: *mut PortPilotHandle,
    stream_kind_utf8: *const c_char,
) -> i32 {
    if handle.is_null() || stream_kind_utf8.is_null() {
        return -1;
    }
    let handle = unsafe { &*handle };
    let Ok(kind) = unsafe { CStr::from_ptr(stream_kind_utf8) }.to_str() else {
        return -1;
    };
    let kind_str = kind.to_string();

    let token = CancellationToken::new();
    {
        let mut map = handle.streams.lock().unwrap();
        if let Some(old) = map.insert(kind_str.clone(), token.clone()) {
            old.cancel();
        }
    }

    let engine = handle.engine.clone();
    let cb = handle.callback.clone();
    handle.runtime.spawn(async move {
        let Ok(client) = engine.get_client().await else {
            return;
        };
        match kind_str.as_str() {
            "traffic" => {
                let _ = client
                    .stream_traffic(token, |tick| {
                        if let Ok(v) = serde_json::to_value(&tick) {
                            cb.emit(&StreamEvent {
                                kind: "traffic".to_string(),
                                payload: v,
                            });
                        }
                    })
                    .await;
            }
            "connections" => {
                let _ = client
                    .stream_connections(token, |snap| {
                        if let Ok(v) = serde_json::to_value(&snap) {
                            cb.emit(&StreamEvent {
                                kind: "connections".to_string(),
                                payload: v,
                            });
                        }
                    })
                    .await;
            }
            "logs" => {
                let _ = client
                    .stream_logs("info", token, |ev| {
                        if let Ok(v) = serde_json::to_value(&ev) {
                            cb.emit(&StreamEvent {
                                kind: "logs".to_string(),
                                payload: v,
                            });
                        }
                    })
                    .await;
            }
            _ => {}
        }
    });

    0
}

#[no_mangle]
pub extern "C" fn pp_stop_stream(
    handle: *mut PortPilotHandle,
    stream_kind_utf8: *const c_char,
) -> i32 {
    if handle.is_null() || stream_kind_utf8.is_null() {
        return -1;
    }
    let handle = unsafe { &*handle };
    let Ok(kind) = unsafe { CStr::from_ptr(stream_kind_utf8) }.to_str() else {
        return -1;
    };
    if let Ok(mut map) = handle.streams.lock() {
        if kind == "all" {
            for (_, tok) in map.drain() {
                tok.cancel();
            }
        } else if let Some(tok) = map.remove(kind) {
            tok.cancel();
        }
    }
    0
}
