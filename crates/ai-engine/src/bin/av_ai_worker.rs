use av_ai_engine::{
    read_f32le_file, LlamaCliTranslatorEngine, MockAsrEngine, MockTranslatorEngine,
    WhisperCliAsrEngine,
};
use av_core_types::{AsrEngine, TranslatorEngine, WorkerRequest, WorkerResponse};
use std::path::Path;
use tokio::io::{self, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tracing::{error, info};

enum WorkerAsrBackend {
    WhisperCli(WhisperCliAsrEngine),
    Mock(MockAsrEngine),
}

enum WorkerTranslatorBackend {
    LlamaCli(LlamaCliTranslatorEngine),
    Mock(MockTranslatorEngine),
}

#[tokio::main]
async fn main() {
    // Log strictly to stderr so stdout remains a clean JSON-RPC channel.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let mock_mode = matches!(
        std::env::var("AV_WORKER_MOCK").ok().as_deref(),
        Some("1") | Some("true") | Some("TRUE")
    );

    info!(mock_mode, "av-ai-worker started");

    let asr = if mock_mode {
        WorkerAsrBackend::Mock(MockAsrEngine::new())
    } else {
        WorkerAsrBackend::WhisperCli(WhisperCliAsrEngine::from_env(true))
    };

    let translator = if mock_mode {
        WorkerTranslatorBackend::Mock(MockTranslatorEngine::new())
    } else {
        WorkerTranslatorBackend::LlamaCli(LlamaCliTranslatorEngine::from_env(true, 4096))
    };

    let stdin = io::stdin();
    let mut lines = BufReader::new(stdin).lines();
    let mut stdout = io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let request: WorkerRequest = match serde_json::from_str(trimmed) {
            Ok(req) => req,
            Err(err) => {
                let resp = WorkerResponse::Error {
                    request_id: None,
                    message: format!("Invalid WorkerRequest JSON: {}", err),
                };
                if write_response(&mut stdout, &resp).await.is_err() {
                    break;
                }
                continue;
            }
        };

        let is_shutdown = matches!(request, WorkerRequest::Shutdown);
        let response = handle_request(request, &asr, &translator).await;

        if let Err(err) = write_response(&mut stdout, &response).await {
            error!(error = %err, "Failed writing WorkerResponse to stdout; exiting");
            break;
        }

        if is_shutdown {
            info!("av-ai-worker received Shutdown; exiting cleanly");
            break;
        }
    }
}

async fn handle_request(
    request: WorkerRequest,
    asr: &WorkerAsrBackend,
    translator: &WorkerTranslatorBackend,
) -> WorkerResponse {
    match request {
        WorkerRequest::HealthCheck => WorkerResponse::Ok {
            message: "pong".to_string(),
        },

        WorkerRequest::LoadAsr {
            model_path,
            use_gpu,
        } => {
            let res = match asr {
                WorkerAsrBackend::WhisperCli(engine) => {
                    engine.set_use_gpu(use_gpu).await;
                    engine.load_model(Path::new(&model_path)).await
                }
                WorkerAsrBackend::Mock(engine) => engine.load_model(Path::new(&model_path)).await,
            };
            match res {
                Ok(()) => WorkerResponse::Ok {
                    message: format!("ASR loaded: {}", model_path),
                },
                Err(e) => WorkerResponse::Error {
                    request_id: None,
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::UnloadAsr => {
            let res = match asr {
                WorkerAsrBackend::WhisperCli(engine) => engine.unload_model().await,
                WorkerAsrBackend::Mock(engine) => engine.unload_model().await,
            };
            match res {
                Ok(()) => WorkerResponse::Ok {
                    message: "ASR unloaded".to_string(),
                },
                Err(e) => WorkerResponse::Error {
                    request_id: None,
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::Transcribe {
            request_id,
            pcm_file_path,
            sample_rate,
            offset_ms,
            params,
        } => {
            let samples = match read_f32le_file(Path::new(&pcm_file_path)).await {
                Ok(s) => s,
                Err(e) => {
                    return WorkerResponse::Error {
                        request_id: Some(request_id),
                        message: format!("Failed reading PCM file: {}", e),
                    };
                }
            };

            let res = match asr {
                WorkerAsrBackend::WhisperCli(engine) => {
                    engine
                        .transcribe_pcm(&samples, sample_rate, offset_ms, &params)
                        .await
                }
                WorkerAsrBackend::Mock(engine) => {
                    engine
                        .transcribe_pcm(&samples, sample_rate, offset_ms, &params)
                        .await
                }
            };

            match res {
                Ok(segments) => WorkerResponse::Transcribed {
                    request_id,
                    segments,
                },
                Err(e) => WorkerResponse::Error {
                    request_id: Some(request_id),
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::LoadLlm {
            model_path,
            use_gpu,
            context_size,
        } => {
            let res = match translator {
                WorkerTranslatorBackend::LlamaCli(engine) => {
                    engine.configure(use_gpu, context_size).await;
                    engine.load_model(Path::new(&model_path)).await
                }
                WorkerTranslatorBackend::Mock(engine) => {
                    engine.load_model(Path::new(&model_path)).await
                }
            };
            match res {
                Ok(()) => WorkerResponse::Ok {
                    message: format!("LLM loaded: {}", model_path),
                },
                Err(e) => WorkerResponse::Error {
                    request_id: None,
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::UnloadLlm => {
            let res = match translator {
                WorkerTranslatorBackend::LlamaCli(engine) => engine.unload_model().await,
                WorkerTranslatorBackend::Mock(engine) => engine.unload_model().await,
            };
            match res {
                Ok(()) => WorkerResponse::Ok {
                    message: "LLM unloaded".to_string(),
                },
                Err(e) => WorkerResponse::Error {
                    request_id: None,
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::TranslateBatch {
            request_id,
            lines,
            context,
            style,
            glossary,
        } => {
            let res = match translator {
                WorkerTranslatorBackend::LlamaCli(engine) => {
                    engine
                        .translate_batch(&lines, &context, style, &glossary)
                        .await
                }
                WorkerTranslatorBackend::Mock(engine) => {
                    engine
                        .translate_batch(&lines, &context, style, &glossary)
                        .await
                }
            };
            match res {
                Ok(translations) => WorkerResponse::Translated {
                    request_id,
                    translations,
                },
                Err(e) => WorkerResponse::Error {
                    request_id: Some(request_id),
                    message: e.to_string(),
                },
            }
        }

        WorkerRequest::Shutdown => WorkerResponse::Ok {
            message: "shutting_down".to_string(),
        },
    }
}

async fn write_response(stdout: &mut io::Stdout, resp: &WorkerResponse) -> io::Result<()> {
    let mut json =
        serde_json::to_string(resp).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    json.push('\n');
    stdout.write_all(json.as_bytes()).await?;
    stdout.flush().await
}
