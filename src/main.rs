#[cfg(feature = "gui")]
mod gui;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use murmur::{audio, export, models, paths, tools, transcript, whisper};
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "murmur",
    version,
    about = "Локальная расшифровка аудио и видео для Windows"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Расшифровать аудио или видео
    Transcribe {
        input: PathBuf,
        #[arg(short, long, default_value = "small")]
        model: String,
        #[arg(short, long, default_value = "auto")]
        lang: String,
        #[arg(short, long, default_value = "srt")]
        format: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        translate: bool,
        #[arg(long)]
        high_accuracy: bool,
        #[arg(long, default_value_t = 6)]
        threads: u32,
        /// Словарь имён и терминов для whisper
        #[arg(long, default_value = "")]
        prompt: String,
        /// Определить спикеров по тону голоса
        #[arg(long)]
        diarize: bool,
        /// Количество спикеров: 0 — авто
        #[arg(long, default_value_t = 0)]
        speakers: u32,
    },
    /// Список, скачивание и путь к моделям
    Models {
        #[command(subcommand)]
        command: ModelCommand,
    },
    /// Внешние инструменты (whisper.cpp, ffmpeg, yt-dlp)
    Tools {
        #[command(subcommand)]
        command: ToolCommand,
    },
    /// Список микрофонов для записи
    Devices,
    /// Проверить определение лиц на видео
    Faces { input: PathBuf },
    /// Проверить захват системного звука (WASAPI loopback)
    LoopbackTest {
        #[arg(long, default_value_t = 1)]
        seconds: u64,
    },
    /// Проверить запись с устройства (без интерфейса)
    RecordTest {
        device: String,
        #[arg(long)]
        system: bool,
        #[arg(long, default_value_t = 1)]
        seconds: u64,
    },
    /// Сделать вертикальный клип
    Clip {
        input: PathBuf,
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long, default_value_t = 5.0)]
        end: f64,
        #[arg(long, default_value = "clip")]
        title: String,
        /// Не искать лица, вписать видео с размытым фоном
        #[arg(long)]
        no_face_crop: bool,
        /// Стиль субтитров: karaoke, bold, neon, minimal
        #[arg(long, default_value = "karaoke")]
        subtitle_style: String,
        /// JSON расшифровки для субтитров
        #[arg(long)]
        transcript: Option<PathBuf>,
    },
    /// Шахматный разбор диалога
    Review {
        transcript: PathBuf,
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long)]
        end: Option<f64>,
        #[arg(long, default_value = "")]
        white: String,
        #[arg(long, default_value = "")]
        black: String,
        #[arg(long, default_value = "gpt-oss:20b")]
        model: String,
        #[arg(long, default_value = "http://127.0.0.1:11434")]
        base_url: String,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        no_render: bool,
        #[arg(long)]
        no_face_crop: bool,
    },
    /// Открыть графический интерфейс
    Gui,
}

#[derive(Subcommand)]
enum ModelCommand {
    List,
    Download { id: String },
    Path { id: String },
}

#[derive(Subcommand)]
enum ToolCommand {
    InstallWhisper,
    InstallYtdlp,
    Check,
}

fn main() -> Result<()> {
    paths::ensure_dirs()?;
    let cli = Cli::parse();

    match cli.command {
        None | Some(Commands::Gui) => run_gui(),
        Some(Commands::Transcribe {
            input,
            model,
            lang,
            format,
            output,
            translate,
            high_accuracy,
            threads,
            prompt,
            diarize,
            speakers,
        }) => transcribe(
            input,
            model,
            lang,
            format,
            output,
            translate,
            high_accuracy,
            threads,
            prompt,
            diarize,
            speakers,
        ),
        Some(Commands::Models { command }) => match command {
            ModelCommand::List => list_models(),
            ModelCommand::Download { id } => download_model(&id),
            ModelCommand::Path { id } => {
                let model =
                    models::find(&id).with_context(|| format!("Неизвестная модель: {id}"))?;
                let path = models::path(model);
                println!("{}", path.display());
                if !path.is_file() {
                    bail!("Модель не установлена. Скачайте: murmur models download {id}");
                }
                Ok(())
            }
        },
        Some(Commands::Tools { command }) => match command {
            ToolCommand::InstallWhisper => {
                let path =
                    tools::install_whisper(|progress, status| eprint_progress(progress, status))?;
                eprintln!();
                println!("whisper-cli: {}", path.display());
                Ok(())
            }
            ToolCommand::InstallYtdlp => {
                let path = murmur::downloader::install(|progress, status| {
                    eprint_progress(progress, status)
                })?;
                eprintln!();
                println!("yt-dlp: {}", path.display());
                Ok(())
            }
            ToolCommand::Check => {
                tools::check()?;
                Ok(())
            }
        },
        Some(Commands::Devices) => {
            let devices = murmur::recorder::list_input_devices()?;
            if devices.is_empty() {
                println!("Микрофоны не найдены");
            }
            for device in devices {
                println!("{device}");
            }
            Ok(())
        }
        Some(Commands::Faces { input }) => {
            let duration = audio::probe_duration(&input).unwrap_or(5.0);
            let path = murmur::face::detect(&input, 0.0, duration)?;
            println!("scaled width: {:.0}", path.scaled_width);
            for point in &path.points {
                println!("{:.2}\t{:.3}", point.t, point.x);
            }
            println!("crop samples:");
            for (t, x) in path.crop_samples(duration) {
                println!("{:.2}\t{:.1}", t, x);
            }
            Ok(())
        }
        Some(Commands::LoopbackTest { seconds }) => {
            let loopback = murmur::loopback::Loopback::start()?;
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            let path = loopback.stop()?;
            let size = std::fs::metadata(&path)?.len();
            println!("loopback: {} bytes\n{}", size, path.display());
            let _ = std::fs::remove_file(&path);
            Ok(())
        }
        Some(Commands::RecordTest {
            device,
            system,
            seconds,
        }) => {
            let recorder = murmur::recorder::Recorder::start(
                &device,
                if system { Some("__loopback__") } else { None },
            )?;
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            let recording = recorder.stop()?;
            println!(
                "mixed: {} bytes\n{}\nmic: {:?}\nsystem: {:?}",
                std::fs::metadata(&recording.path)?.len(),
                recording.path.display(),
                recording.mic,
                recording.system
            );
            for path in [Some(recording.path), recording.mic, recording.system]
                .into_iter()
                .flatten()
            {
                let _ = std::fs::remove_file(path);
            }
            Ok(())
        }
        Some(Commands::Clip {
            input,
            start,
            end,
            title,
            no_face_crop,
            subtitle_style,
            transcript: json,
        }) => {
            let duration = audio::probe_duration(&input).ok();
            let mut transcript = if let Some(json) = json {
                let text = std::fs::read_to_string(&json)
                    .with_context(|| format!("Не удалось прочитать {}", json.display()))?;
                serde_json::from_str::<transcript::Transcript>(&text)
                    .with_context(|| format!("Невалидный JSON: {}", json.display()))?
            } else {
                transcript::Transcript {
                    id: String::new(),
                    title: title.clone(),
                    source_path: input.display().to_string(),
                    model: String::new(),
                    language: None,
                    duration,
                    created_at: String::new(),
                    segments: vec![transcript::Segment {
                        start,
                        end,
                        text: title.clone(),
                        speaker: None,
                        words: None,
                    }],
                    analysis: None,
                    playback_path: None,
                    chess_review: None,
                }
            };
            transcript.source_path = input.display().to_string();
            transcript.duration = transcript.duration.or(duration);
            let style = murmur::clips::CaptionStyle::from_id(&subtitle_style)
                .with_context(|| format!("Неизвестный стиль: {subtitle_style}"))?;
            let path = murmur::clips::render(
                &transcript,
                start,
                end,
                &title,
                !no_face_crop,
                style,
                |progress, status| eprint_progress(progress, status),
            )?;
            eprintln!();
            println!("{}", path.display());
            Ok(())
        }
        Some(Commands::Review {
            transcript: json,
            start,
            end,
            white,
            black,
            model,
            base_url,
            output,
            no_render,
            no_face_crop,
        }) => {
            let text = std::fs::read_to_string(&json)
                .with_context(|| format!("Не удалось прочитать {}", json.display()))?;
            let mut transcript = serde_json::from_str::<transcript::Transcript>(&text)
                .with_context(|| format!("Невалидный JSON: {}", json.display()))?;
            let end = end.unwrap_or_else(|| transcript.duration.unwrap_or(60.0));
            let review = murmur::chess::generate(
                &transcript,
                start,
                end,
                &white,
                &black,
                &base_url,
                &model,
                |progress, status| eprint_progress(progress, status),
            )?;
            transcript.chess_review = Some(review.clone());
            if no_render {
                eprintln!();
                println!("{}", serde_json::to_string_pretty(&review)?);
                return Ok(());
            }
            let title = transcript.title.clone();
            let path = murmur::chess_render::render(
                &transcript,
                &title,
                !no_face_crop,
                |progress, status| eprint_progress(progress, status),
            )?;
            let path = if let Some(output) = output {
                std::fs::copy(&path, &output)
                    .with_context(|| format!("Не удалось сохранить {}", output.display()))?;
                output
            } else {
                path
            };
            eprintln!();
            println!("{}", path.display());
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn transcribe(
    input: PathBuf,
    model_id: String,
    lang: String,
    format_id: String,
    output: Option<PathBuf>,
    translate: bool,
    high_accuracy: bool,
    threads: u32,
    prompt: String,
    diarize: bool,
    speakers: u32,
) -> Result<()> {
    let model =
        models::find(&model_id).with_context(|| format!("Неизвестная модель: {model_id}"))?;
    if !models::is_installed(model) {
        bail!(
            "Модель «{}» не установлена. Скачайте: murmur models download {}",
            model.name,
            model.id
        );
    }
    if paths::whisper_cli().is_none() {
        bail!("whisper-cli.exe не найден. Установите: murmur tools install-whisper");
    }

    let format = export::ExportFormat::from_id(&format_id)
        .with_context(|| format!("Неизвестный формат: {format_id}"))?;

    let prepared = audio::prepare(&input, |progress, status| {
        eprint_progress(progress * 0.10, status)
    })?;

    let mut raw = whisper::transcribe(
        &prepared.wav,
        &whisper::Options {
            model_path: models::path(model),
            language: lang,
            translate,
            high_accuracy,
            threads,
            prompt,
        },
        |progress, status| eprint_progress(0.08 + progress * 0.82, status),
    )?;
    if diarize || speakers > 0 {
        let _ = murmur::diarize::align_segments(&prepared.wav, &mut raw.segments);
        let requested = if speakers == 0 {
            None
        } else {
            Some(speakers as usize)
        };
        let labeled =
            murmur::diarize::assign_best(&prepared.wav, &mut raw.segments, requested, |p, s| {
                eprint_progress(0.90 + p * 0.08, s)
            });
        if !labeled {
            eprintln!("Спикеры не определены");
        }
    }
    eprint_progress(0.99, "Сохранение...");

    let title = input
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("Запись")
        .to_string();
    let mut transcript = transcript::Transcript {
        id: murmur::library::new_id(),
        title,
        source_path: input.display().to_string(),
        model: model.id.to_string(),
        language: raw.language,
        duration: prepared.duration,
        created_at: chrono::Local::now().to_rfc3339(),
        segments: raw.segments,
        analysis: None,
        playback_path: None,
        chess_review: None,
    };

    murmur::media::ensure_playback(&mut transcript).ok();
    murmur::library::save(&transcript)?;

    let output_path = output.unwrap_or_else(|| input.with_extension(format.extension()));
    std::fs::write(&output_path, export::render(&transcript, format))
        .with_context(|| format!("Не удалось записать {}", output_path.display()))?;

    let _ = std::fs::remove_file(&prepared.wav);
    eprintln!();

    println!(
        "Готово: {} сегментов, язык {}, длительность {}",
        transcript.segments.len(),
        transcript.language.as_deref().unwrap_or("—"),
        transcript
            .duration
            .map(format_duration)
            .unwrap_or_else(|| "—".to_string())
    );
    println!("Файл: {}", output_path.display());
    Ok(())
}

fn list_models() -> Result<()> {
    println!(
        "{:<22} {:<12} {:>8}  {:<12} {}",
        "ID", "Название", "Размер", "Статус", "Путь"
    );
    for model in models::MODELS {
        let installed = models::is_installed(model);
        let status = if installed {
            "установлена"
        } else {
            "нет"
        };
        let path = if installed {
            models::path(model).display().to_string()
        } else {
            String::new()
        };
        println!(
            "{:<22} {:<12} {:>6} МБ  {:<12} {}",
            model.id, model.name, model.size_mb, status, path
        );
    }
    Ok(())
}

fn download_model(id: &str) -> Result<()> {
    let model = models::find(id).with_context(|| format!("Неизвестная модель: {id}"))?;
    if models::is_installed(model) {
        println!("Уже установлена: {}", models::path(model).display());
        return Ok(());
    }
    let path = models::download(model, |progress, status| eprint_progress(progress, status))?;
    eprintln!();
    println!("Модель установлена: {}", path.display());
    Ok(())
}

fn eprint_progress(progress: f32, status: &str) {
    eprint!("\r{:>3.0}%  {:<32}", progress * 100.0, status);
    let _ = std::io::stderr().flush();
}

#[cfg(feature = "gui")]
fn run_gui() -> Result<()> {
    gui::run()
}

#[cfg(not(feature = "gui"))]
fn run_gui() -> Result<()> {
    bail!("GUI отключён в этой сборке")
}

fn format_duration(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total / 60) % 60,
        total % 60
    )
}
