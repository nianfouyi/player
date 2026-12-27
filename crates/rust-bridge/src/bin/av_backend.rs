use std::sync::Arc;

use av_core_types::{DownloadProgress, HardwareTier, PipelineConfig};
use av_model_manager::ModelRegistry;
use av_rust_bridge::api;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tracing::{error, info};

#[derive(Debug, Deserialize)]
struct RpcRequest {
    id: u64,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct RpcResponse {
    id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct RpcEvent<T: Serialize> {
    event: &'static str,
    data: T,
}

type SharedStdout = Arc<Mutex<tokio::io::Stdout>>;

async fn write_json_line<T: Serialize>(stdout: &SharedStdout, payload: &T) {
    if let Ok(mut line) = serde_json::to_string(payload) {
        line.push('\n');
        let mut out = stdout.lock().await;
        let _ = out.write_all(line.as_bytes()).await;
        let _ = out.flush().await;
    }
}

async fn send_ok(stdout: &SharedStdout, id: u64, result: Value) {
    write_json_line(
        stdout,
        &RpcResponse {
            id,
            result: Some(result),
            error: None,
        },
    )
    .await;
}

async fn send_err(stdout: &SharedStdout, id: u64, message: impl Into<String>) {
    write_json_line(
        stdout,
        &RpcResponse {
            id,
            result: None,
            error: Some(message.into()),
        },
    )
    .await;
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    info!("av-backend NDJSON-RPC server started");

    let stdout: SharedStdout = Arc::new(Mutex::new(tokio::io::stdout()));
    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: RpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                error!(error = %e, "Invalid JSON-RPC request");
                continue;
            }
        };

        if req.method == "shutdown" {
            api::shutdown_backend().await;
            send_ok(&stdout, req.id, json!(true)).await;
            break;
        }

        // Run fast metadata/control requests inline to preserve ordering;
        // spawn long-running I/O requests concurrently so downloads and playback never block each other.
        if matches!(req.method.as_str(), "download_model" | "open_video") {
            let stdout_clone = Arc::clone(&stdout);
            tokio::spawn(async move {
                handle_request(req, stdout_clone).await;
            });
        } else {
            handle_request(req, Arc::clone(&stdout)).await;
        }
    }

    api::shutdown_backend().await;
    info!("av-backend exiting");
}

async fn handle_request(req: RpcRequest, stdout: SharedStdout) {
    let id = req.id;
    let params = req.params;

    match req.method.as_str() {
        "initialize" => {
            let app_data_dir = params
                .get("app_data_dir")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();

            // Always run real backend (never fake/mock data).
            match api::init_backend(app_data_dir, false) {
                Ok(hardware) => {
                    if let Ok(mut rx) = api::subscribe_events() {
                        let out = Arc::clone(&stdout);
                        tokio::spawn(async move {
                            while let Ok(ev) = rx.recv().await {
                                write_json_line(
                                    &out,
                                    &RpcEvent {
                                        event: "scheduler",
                                        data: ev,
                                    },
                                )
                                .await;
                            }
                        });
                    }
                    let models_dir = api::models_dir().unwrap_or_default();
                    send_ok(
                        &stdout,
                        id,
                        json!({
                            "hardware": hardware,
                            "models_dir": models_dir,
                        }),
                    )
                    .await;
                }
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "detect_hardware" => {
            let hw = api::detect_hardware();
            send_ok(&stdout, id, serde_json::to_value(hw).unwrap_or(Value::Null)).await;
        }
        "list_all_models" => {
            let catalog = ModelRegistry::default_japanese_catalog();
            send_ok(
                &stdout,
                id,
                serde_json::to_value(catalog).unwrap_or(Value::Null),
            )
            .await;
        }
        "list_recommended_models" => {
            let tier_opt: Option<HardwareTier> = params
                .get("tier")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let models = match tier_opt {
                Some(t) => Ok(ModelRegistry::recommended_bundle(t)),
                None => api::recommended_models(),
            };
            match models {
                Ok(list) => {
                    send_ok(&stdout, id, serde_json::to_value(list).unwrap_or(Value::Null)).await
                }
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "get_model_statuses" => match api::list_models() {
            Ok(pairs) => {
                let mut map = serde_json::Map::new();
                for (spec, prog) in pairs {
                    if let Ok(v) = serde_json::to_value(prog) {
                        map.insert(spec.id, v);
                    }
                }
                send_ok(&stdout, id, Value::Object(map)).await;
            }
            Err(e) => send_err(&stdout, id, e.to_string()).await,
        },
        "download_model" => {
            let Some(model_id) = params.get("model_id").and_then(Value::as_str) else {
                send_err(&stdout, id, "Missing model_id").await;
                return;
            };
            let model_id = model_id.to_string();
            let (tx, mut rx) = tokio::sync::mpsc::channel::<DownloadProgress>(64);
            let out_stream = Arc::clone(&stdout);

            let forwarder = tokio::spawn(async move {
                while let Some(prog) = rx.recv().await {
                    write_json_line(
                        &out_stream,
                        &RpcEvent {
                            event: "download_progress",
                            data: prog,
                        },
                    )
                    .await;
                }
            });

            let result = api::download_model_with_progress(model_id, Some(tx)).await;
            let _ = forwarder.await;

            match result {
                Ok(path) => send_ok(&stdout, id, json!({ "path": path })).await,
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "delete_model" => {
            let Some(model_id) = params.get("model_id").and_then(Value::as_str) else {
                send_err(&stdout, id, "Missing model_id").await;
                return;
            };
            match api::delete_model(model_id.to_string()) {
                Ok(()) => send_ok(&stdout, id, json!(true)).await,
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "import_offline_models" => {
            let Some(dir) = params.get("directory_path").and_then(Value::as_str) else {
                send_err(&stdout, id, "Missing directory_path").await;
                return;
            };
            match api::import_offline_directory(dir.to_string()) {
                Ok(imported) => {
                    send_ok(
                        &stdout,
                        id,
                        serde_json::to_value(imported).unwrap_or(Value::Null),
                    )
                    .await
                }
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "open_video" => {
            let Some(file_path) = params.get("file_path").and_then(Value::as_str) else {
                send_err(&stdout, id, "Missing file_path").await;
                return;
            };
            if let Some(cfg_val) = params.get("config") {
                if let Ok(cfg) = serde_json::from_value::<PipelineConfig>(cfg_val.clone()) {
                    let _ = api::update_config(cfg);
                }
            }
            match api::open_video(file_path.to_string()).await {
                Ok(session) => {
                    send_ok(
                        &stdout,
                        id,
                        serde_json::to_value(session).unwrap_or(Value::Null),
                    )
                    .await
                }
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "close_session" => match api::close_session() {
            Ok(()) => send_ok(&stdout, id, json!(true)).await,
            Err(e) => send_err(&stdout, id, e.to_string()).await,
        },
        "notify_playback_position" => {
            let pos = params
                .get("position_ms")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            match api::notify_playback_position(pos) {
                Ok(()) => send_ok(&stdout, id, json!(true)).await,
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "notify_seek" => {
            let pos = params
                .get("target_position_ms")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            match api::notify_seek(pos) {
                Ok(()) => send_ok(&stdout, id, json!(true)).await,
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "get_config" => match api::get_config() {
            Ok(cfg) => {
                send_ok(
                    &stdout,
                    id,
                    serde_json::to_value(cfg).unwrap_or(Value::Null),
                )
                .await
            }
            Err(e) => send_err(&stdout, id, e.to_string()).await,
        },
        "update_config" => {
            let Some(cfg_val) = params.get("config") else {
                send_err(&stdout, id, "Missing config").await;
                return;
            };
            match serde_json::from_value::<PipelineConfig>(cfg_val.clone()) {
                Ok(cfg) => match api::update_config(cfg) {
                    Ok(()) => send_ok(&stdout, id, json!(true)).await,
                    Err(e) => send_err(&stdout, id, e.to_string()).await,
                },
                Err(e) => send_err(&stdout, id, format!("Invalid config: {e}")).await,
            }
        }
        "get_coverage" => match api::get_coverage() {
            Ok(cov) => {
                send_ok(&stdout, id, serde_json::to_value(cov).unwrap_or(Value::Null)).await
            }
            Err(e) => send_err(&stdout, id, e.to_string()).await,
        },
        "get_segments" => match api::get_segments() {
            Ok(segs) => {
                send_ok(
                    &stdout,
                    id,
                    serde_json::to_value(segs).unwrap_or(Value::Null),
                )
                .await
            }
            Err(e) => send_err(&stdout, id, e.to_string()).await,
        },
        "edit_segment" => {
            let Some(seg_id) = params.get("segment_id").and_then(Value::as_str) else {
                send_err(&stdout, id, "Missing segment_id").await;
                return;
            };
            let Some(ja_text) = params.get("ja_text").and_then(Value::as_str) else {
                send_err(&stdout, id, "Missing ja_text").await;
                return;
            };
            let zh_text = params
                .get("zh_text")
                .and_then(Value::as_str)
                .map(str::to_string);
            match api::edit_segment(seg_id.to_string(), ja_text.to_string(), zh_text) {
                Ok(seg) => {
                    send_ok(&stdout, id, serde_json::to_value(seg).unwrap_or(Value::Null)).await
                }
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "reprocess_chunk" => {
            let Some(idx) = params.get("chunk_index").and_then(Value::as_u64) else {
                send_err(&stdout, id, "Missing chunk_index").await;
                return;
            };
            match api::reprocess_chunk(idx as u32) {
                Ok(()) => send_ok(&stdout, id, json!(true)).await,
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        "export_srt" => {
            let output_path = params
                .get("output_path")
                .and_then(Value::as_str)
                .map(str::to_string);
            match api::export_srt(output_path) {
                Ok(path) => send_ok(&stdout, id, json!({ "path": path })).await,
                Err(e) => send_err(&stdout, id, e.to_string()).await,
            }
        }
        other => send_err(&stdout, id, format!("Unknown RPC method: {other}")).await,
    }
}
