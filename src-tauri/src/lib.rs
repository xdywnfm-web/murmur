use murmur::recorder::Recorder;
use murmur::{audio, export, models, paths, tools, transcript::Transcript, whisper};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Clone, Serialize)]
struct Progress {
    progress: f32,
    status: String,
}

#[derive(Serialize)]
struct ModelInfo {
    id: String,
    name: String,
    size_mb: u32,
    installed: bool,
    note: String,
}

#[derive(Serialize)]
struct ToolsStatus {
    whisper: Option<String>,
    ffmpeg: String,
    ytdlp: Option<String>,
    speaker_model: bool,
}

#[tauri::command]
fn list_models() -> Vec<ModelInfo> {
    models::MODELS
        .iter()
        .map(|model| ModelInfo {
            id: model.id.to_string(),
            name: model.name.to_string(),
            size_mb: model.size_mb,
            installed: models::is_installed(model),
            note: model.note.to_string(),
        })
        .collect()
}

#[tauri::command]
fn tools_status() -> ToolsStatus {
    ToolsStatus {
        whisper: paths::whisper_cli().map(|path| path.display().to_string()),
        ffmpeg: paths::ffmpeg().display().to_string(),
        ytdlp: murmur::downloader::binary().map(|path| path.display().to_string()),
        speaker_model: murmur::sherpa::installed(),
    }
}

#[tauri::command]
async fn install_whisper(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        tools::install_whisper(|progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn download_model(app: AppHandle, id: String) -> Result<String, String> {
    let model = models::find(&id).ok_or_else(|| format!("Неизвестная модель: {id}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        models::download(model, |progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn transcribe(
    app: AppHandle,
    input: String,
    model: String,
    lang: String,
    translate: bool,
    high_accuracy: bool,
    threads: u32,
    mic: Option<String>,
    system: Option<String>,
    speaker_count: u32,
    prompt: String,
) -> Result<Transcript, String> {
    let model_ref =
        models::find(&model).ok_or_else(|| format!("Неизвестная модель: {model}"))?;
    if !models::is_installed(model_ref) {
        return Err(format!(
            "Модель «{}» не установлена. Скачайте её в настройках.",
            model_ref.name
        ));
    }
    if paths::whisper_cli().is_none() {
        return Err("whisper-cli не установлен. Нажмите «Установить whisper.cpp».".to_string());
    }

    let input_path = std::path::PathBuf::from(&input);
    let tracks = match (mic, system) {
        (Some(mic), Some(system)) => Some((std::path::PathBuf::from(mic), std::path::PathBuf::from(system))),
        _ => None,
    };

    tauri::async_runtime::spawn_blocking(move || {
        let prepared = audio::prepare(&input_path, |progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress: progress * 0.08,
                    status: status.to_string(),
                },
            );
        })
        .map_err(|error| error.to_string())?;

        let options = |language: &str| whisper::Options {
            model_path: models::path(model_ref),
            language: language.to_string(),
            translate,
            high_accuracy,
            threads,
            prompt: prompt.clone(),
        };

        let (segments, language) = if let Some((mic, system)) = tracks {
            let mic_prepared = audio::prepare(&mic, |_, _| {})
                .map_err(|error| format!("Микрофон: {error}"))?;
            let system_prepared = audio::prepare(&system, |_, _| {})
                .map_err(|error| format!("Системный звук: {error}"))?;

            let mic_raw = whisper::transcribe(&mic_prepared.wav, &options(&lang), |progress, status| {
                let _ = app.emit(
                    "murmur-progress",
                    Progress {
                        progress: 0.08 + progress * 0.40,
                        status: status.to_string(),
                    },
                );
            })
            .map_err(|error| format!("Микрофон: {error}"))?;

            let system_raw = whisper::transcribe(&system_prepared.wav, &options(&lang), |progress, status| {
                let _ = app.emit(
                    "murmur-progress",
                    Progress {
                        progress: 0.48 + progress * 0.38,
                        status: status.to_string(),
                    },
                );
            })
            .map_err(|error| format!("Системный звук: {error}"))?;

            let language = mic_raw.language.clone().or(system_raw.language);
            let mut mic_segments = mic_raw.segments;
            let mut system_segments = system_raw.segments;
            murmur::diarize::align_segments(&mic_prepared.wav, &mut mic_segments).ok();
            murmur::diarize::align_segments(&system_prepared.wav, &mut system_segments).ok();
            let _ = std::fs::remove_file(&mic_prepared.wav);
            let _ = std::fs::remove_file(&system_prepared.wav);
            let segments = murmur::transcript::merge_speakers(mic_segments, system_segments);
            (segments, language)
        } else {
            let mut raw = whisper::transcribe(&prepared.wav, &options(&lang), |progress, status| {
                let _ = app.emit(
                    "murmur-progress",
                    Progress {
                        progress: 0.08 + progress * 0.82,
                        status: status.to_string(),
                    },
                );
            })
            .map_err(|error| error.to_string())?;
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress: 0.91,
                    status: "Синхронизация субтитров...".to_string(),
                },
            );
            murmur::diarize::align_segments(&prepared.wav, &mut raw.segments).ok();
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress: 0.92,
                    status: "Определение спикеров...".to_string(),
                },
            );
            murmur::diarize::assign_best(
                &prepared.wav,
                &mut raw.segments,
                if speaker_count == 0 {
                    None
                } else {
                    Some(speaker_count as usize)
                },
                |p, s| {
                    let _ = app.emit(
                        "murmur-progress",
                        Progress {
                            progress: 0.92 + p * 0.06,
                            status: s.to_string(),
                        },
                    );
                },
            );
            (raw.segments, raw.language)
        };

        let _ = std::fs::remove_file(&prepared.wav);

        let title = input_path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("Запись")
            .to_string();

        let mut transcript = Transcript {
            id: murmur::library::new_id(),
            title,
            source_path: input,
            model: model_ref.id.to_string(),
            language,
            duration: prepared.duration,
            created_at: chrono::Local::now().to_rfc3339(),
            segments,
            analysis: None,
            playback_path: None,
            chess_review: None,
        };

        let _ = app.emit(
            "murmur-progress",
            Progress {
                progress: 0.99,
                status: "Сохранение...".to_string(),
            },
        );
        murmur::media::ensure_playback(&mut transcript).ok();
        murmur::library::save(&transcript).map_err(|error| error.to_string())?;
        Ok(transcript)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn save_transcript(transcript: Transcript, format: String, path: String) -> Result<(), String> {
    let format = export::ExportFormat::from_id(&format)
        .ok_or_else(|| format!("Неизвестный формат: {format}"))?;
    std::fs::write(&path, export::render(&transcript, format))
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn prepare_playback(mut transcript: Transcript) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = murmur::media::ensure_playback(&mut transcript).map_err(|error| error.to_string())?;
        murmur::library::save(&transcript).map_err(|error| error.to_string())?;
        Ok(path.display().to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn rediarize(
    app: AppHandle,
    mut transcript: Transcript,
    speaker_count: u32,
) -> Result<Transcript, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source = std::path::PathBuf::from(&transcript.source_path);
        let source = if source.is_file() {
            source
        } else {
            transcript
                .playback_path
                .as_ref()
                .map(std::path::PathBuf::from)
                .filter(|path| path.is_file())
                .ok_or("Исходный файл и кэш звука не найдены")?
        };
        let prepared = audio::prepare(&source, |_, _| {}).map_err(|error| error.to_string())?;
        let _ = app.emit(
            "murmur-progress",
            Progress {
                progress: 0.03,
                status: "Пересчёт спикеров...".to_string(),
            },
        );
        murmur::diarize::assign_best(
            &prepared.wav,
            &mut transcript.segments,
            if speaker_count == 0 {
                None
            } else {
                Some(speaker_count as usize)
            },
            |p, s| {
                let _ = app.emit(
                    "murmur-progress",
                    Progress {
                        progress: 0.05 + p * 0.90,
                        status: s.to_string(),
                    },
                );
            },
        );
        let _ = std::fs::remove_file(&prepared.wav);
        murmur::library::save(&transcript).map_err(|error| error.to_string())?;
        let _ = app.emit(
            "murmur-progress",
            Progress {
                progress: 1.0,
                status: "Спикеры обновлены".to_string(),
            },
        );
        Ok(transcript)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn list_library() -> Result<Vec<Transcript>, String> {
    murmur::library::list().map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_transcript(id: String) -> Result<(), String> {
    murmur::library::delete(&id).map_err(|error| error.to_string())
}

#[tauri::command]
fn rename_transcript(id: String, title: String) -> Result<(), String> {
    murmur::library::rename(&id, &title).map_err(|error| error.to_string())
}

#[tauri::command]
fn ollama_models(base_url: String) -> Result<Vec<String>, String> {
    murmur::ai::models(&base_url).map_err(|error| error.to_string())
}

#[tauri::command]
async fn analyze_transcript(
    base_url: String,
    model: String,
    transcript: Transcript,
) -> Result<murmur::transcript::Analysis, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let analysis = murmur::ai::analyze(&transcript, &base_url, &model)
            .map_err(|error| error.to_string())?;
        let mut updated = transcript;
        updated.analysis = Some(analysis.clone());
        murmur::library::save(&updated).map_err(|error| error.to_string())?;
        Ok(analysis)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn chat_transcript(
    base_url: String,
    model: String,
    transcript: Transcript,
    question: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        murmur::ai::chat(&transcript, &question, &base_url, &model)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn install_ytdlp(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        murmur::downloader::install(|progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn download_url(
    app: AppHandle,
    url: String,
    audio_only: bool,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        murmur::downloader::download(&url, audio_only, |progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Serialize)]
struct RecordingResult {
    path: String,
    mic: Option<String>,
    system: Option<String>,
    duration: f64,
}

#[tauri::command]
fn list_record_devices() -> Result<Vec<String>, String> {
    murmur::recorder::list_input_devices().map_err(|error| error.to_string())
}

#[tauri::command]
fn start_recording(
    state: State<'_, Mutex<Option<Recorder>>>,
    device: String,
    system_device: Option<String>,
) -> Result<(), String> {
    let mut slot = state.lock().map_err(|error| error.to_string())?;
    if slot.is_some() {
        return Err("Запись уже идёт".to_string());
    }
    let recorder =
        Recorder::start(&device, system_device.as_deref()).map_err(|error| error.to_string())?;
    *slot = Some(recorder);
    Ok(())
}

#[tauri::command]
fn stop_recording(state: State<'_, Mutex<Option<Recorder>>>) -> Result<RecordingResult, String> {
    let mut slot = state.lock().map_err(|error| error.to_string())?;
    let recorder = slot.take().ok_or("Запись не запущена")?;
    let recording = recorder.stop().map_err(|error| error.to_string())?;
    Ok(RecordingResult {
        path: recording.path.display().to_string(),
        mic: recording.mic.map(|path| path.display().to_string()),
        system: recording.system.map(|path| path.display().to_string()),
        duration: recording.duration,
    })
}

#[tauri::command]
async fn render_clip(
    app: AppHandle,
    transcript: Transcript,
    start: f64,
    end: f64,
    title: String,
    smart_crop: bool,
    style: String,
) -> Result<String, String> {
    let style = murmur::clips::CaptionStyle::from_id(&style)
        .ok_or_else(|| format!("Неизвестный стиль: {style}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        murmur::clips::render(
            &transcript,
            start,
            end,
            &title,
            smart_crop,
            style,
            |progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn install_speaker_model(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        murmur::sherpa::install(|progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|_| murmur::sherpa::model_dir().display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn generate_chess_review(
    app: AppHandle,
    base_url: String,
    model: String,
    mut transcript: Transcript,
    start: f64,
    end: f64,
    white_name: String,
    black_name: String,
) -> Result<murmur::chess::ChessReview, String> {
    let review = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        let transcript_ref = transcript.clone();
        move || {
            murmur::chess::generate(
                &transcript_ref,
                start,
                end,
                &white_name,
                &black_name,
                &base_url,
                &model,
                |progress, status| {
                    let _ = app.emit(
                        "murmur-progress",
                        Progress {
                            progress,
                            status: status.to_string(),
                        },
                    );
                },
            )
            .map_err(|error| error.to_string())
        }
    })
    .await
    .map_err(|error| error.to_string())??;

    transcript.chess_review = Some(review.clone());
    murmur::library::save(&transcript).map_err(|error| error.to_string())?;
    Ok(review)
}

#[tauri::command]
async fn render_chess_review(
    app: AppHandle,
    transcript: Transcript,
    title: String,
    smart_crop: bool,
) -> Result<String, String> {
    if transcript.chess_review.is_none() {
        return Err("Сначала сгенерируйте разбор".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        murmur::chess_render::render(&transcript, &title, smart_crop, |progress, status| {
            let _ = app.emit(
                "murmur-progress",
                Progress {
                    progress,
                    status: status.to_string(),
                },
            );
        })
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn smoke_report(ready: bool, text: String) -> Result<(), String> {
    if std::env::var("MURMUR_SMOKE").ok().as_deref() != Some("1") {
        return Err("Smoke mode is off".to_string());
    }
    let path = paths::temp_dir().join("smoke-ui.json");
    let body = serde_json::json!({ "ready": ready, "text": text });
    std::fs::write(&path, body.to_string()).map_err(|error| error.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let smoke = std::env::var("MURMUR_SMOKE").ok().as_deref() == Some("1");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Mutex::new(None::<Recorder>))
        .setup(move |app| {
            if smoke {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    handle.exit(0);
                });
            } else {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if let Some(window) = handle.get_webview_window("main") {
                        if !window.is_visible().unwrap_or(false) {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                });
            }
            Ok(())
        })
        .on_page_load(move |webview, payload| {
            if payload.event() != tauri::webview::PageLoadEvent::Finished {
                return;
            }
            if smoke {
                let script = if let Ok(audio) = std::env::var("MURMUR_SMOKE_AUDIO") {
                    let path = serde_json::to_string(&audio).unwrap_or_else(|_| "\"\"".to_string());
                    format!(
                        r#"(async () => {{
                            const a = new Audio();
                            a.src = window.__TAURI_INTERNALS__.convertFileSrc({path});
                            a.muted = true;
                            const r = {{ src: a.src, can: a.canPlayType('audio/webm; codecs=opus') }};
                            a.onloadedmetadata = () => {{ r.meta = a.duration; }};
                            a.onerror = () => {{ r.err = [a.error && a.error.code, a.error && a.error.message]; }};
                            try {{ await a.play(); r.play = 'ok'; }} catch (e) {{ r.reject = e.name + ': ' + e.message; }}
                            await new Promise(res => setTimeout(res, 2000));
                            r.ready = a.readyState; r.network = a.networkState;
                            window.__TAURI_INTERNALS__.invoke('smoke_report', {{ ready: true, text: JSON.stringify(r) }});
                        }})()"#
                    )
                } else {
                    "window.__TAURI_INTERNALS__.invoke('smoke_report', { ready: !!document.querySelector('.app'), text: document.body.innerText.slice(0, 500) })".to_string()
                };
                let _ = webview.eval(&script);
            } else {
                let _ = webview.window().show();
                let _ = webview.window().set_focus();
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_models,
            tools_status,
            install_whisper,
            download_model,
            transcribe,
            save_transcript,
            list_library,
            delete_transcript,
            rename_transcript,
            prepare_playback,
            rediarize,
            ollama_models,
            analyze_transcript,
            chat_transcript,
            install_ytdlp,
            download_url,
            list_record_devices,
            start_recording,
            stop_recording,
            render_clip,
            install_speaker_model,
            generate_chess_review,
            render_chess_review,
            smoke_report
        ])
        .build(tauri::generate_context!())
        .expect("error while building Murmur");

    app.run(|app_handle, event| match event {
        tauri::RunEvent::ExitRequested { .. } => {
            if let Some(state) = app_handle.try_state::<Mutex<Option<Recorder>>>() {
                if let Ok(mut slot) = state.lock() {
                    if let Some(recorder) = slot.take() {
                        let _ = recorder.stop();
                    }
                }
            }
            murmur::process::kill_all();
        }
        tauri::RunEvent::Exit => murmur::process::kill_all(),
        _ => {}
    });
}
