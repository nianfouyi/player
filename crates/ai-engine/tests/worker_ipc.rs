use av_ai_engine::{SubprocessWorkerClient, WorkerClientConfig};
use av_core_types::{AsrEngine, PipelineConfig, TranslationStyle, TranslatorEngine};
use std::path::{Path, PathBuf};

#[tokio::test]
async fn subprocess_worker_client_end_to_end_mock_ipc() {
    let worker_bin = PathBuf::from(env!("CARGO_BIN_EXE_av-ai-worker"));
    let client = SubprocessWorkerClient::new(WorkerClientConfig {
        worker_binary: worker_bin,
        use_gpu: false,
        llm_context_size: 2048,
        mock_mode: true,
        hard_reset_on_unload: true,
    });

    assert_eq!(client.health_check().await.unwrap(), "pong");

    AsrEngine::load_model(&client, Path::new("/tmp/mock_asr.bin"))
        .await
        .unwrap();

    let params = PipelineConfig::default().defensive_decoding_params();
    let samples = vec![0.05f32; 16_000 * 4];
    let segments = client
        .transcribe_pcm(&samples, 16_000, 10_000, &params)
        .await
        .unwrap();
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].start_ms, 10_000);

    // Unload ASR (triggers hard worker reset in TimeSliced mode).
    AsrEngine::unload_model(&client).await.unwrap();

    // Load LLM on fresh worker and translate.
    TranslatorEngine::load_model(&client, Path::new("/tmp/mock_llm.gguf"))
        .await
        .unwrap();

    let batch: Vec<(String, String)> = segments
        .iter()
        .enumerate()
        .map(|(i, s)| (format!("cue-{}", i), s.text.clone()))
        .collect();

    let translated = client
        .translate_batch(&batch, &[], TranslationStyle::NaturalColloquial, &[])
        .await
        .unwrap();

    assert_eq!(translated.len(), 3);
    assert!(translated[0].1.is_some());

    TranslatorEngine::unload_model(&client).await.unwrap();
    client.shutdown().await.unwrap();
}
