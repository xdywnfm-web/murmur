use eframe::egui;
use murmur::{audio, export, models, paths, transcript::Transcript, whisper};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

enum Msg {
    Progress(f32, String),
    Done(Box<Transcript>),
    Error(String),
    ModelDone(String),
}

pub struct MurmurApp {
    input: Option<PathBuf>,
    model_id: String,
    language: String,
    translate: bool,
    high_accuracy: bool,
    threads: u32,
    busy: bool,
    status: String,
    progress: f32,
    transcript: Option<Transcript>,
    rx: Option<Receiver<Msg>>,
    export_format: export::ExportFormat,
}

impl MurmurApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            input: None,
            model_id: models::default_model().id.to_string(),
            language: "auto".to_string(),
            translate: false,
            high_accuracy: false,
            threads: 6,
            busy: false,
            status: "Выберите файл или перетащите его в окно".to_string(),
            progress: 0.0,
            transcript: None,
            rx: None,
            export_format: export::ExportFormat::Srt,
        }
    }

    fn poll(&mut self) {
        let Some(rx) = self.rx.take() else {
            return;
        };
        let mut keep = true;

        loop {
            match rx.try_recv() {
                Ok(Msg::Progress(progress, status)) => {
                    self.progress = progress;
                    self.status = status;
                }
                Ok(Msg::Done(transcript)) => {
                    self.transcript = Some(*transcript);
                    self.progress = 1.0;
                    self.status = "Готово".to_string();
                    self.busy = false;
                    keep = false;
                    break;
                }
                Ok(Msg::Error(error)) => {
                    self.status = format!("Ошибка: {error}");
                    self.busy = false;
                    keep = false;
                    break;
                }
                Ok(Msg::ModelDone(id)) => {
                    self.status = format!("Модель {id} установлена");
                    self.progress = 1.0;
                    self.busy = false;
                    keep = false;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.busy {
                        self.status = "Фоновая задача завершилась неожиданно".to_string();
                        self.busy = false;
                    }
                    keep = false;
                    break;
                }
            }
        }

        if keep {
            self.rx = Some(rx);
        }
    }

    fn start_transcribe(&mut self, ctx: &egui::Context) {
        let Some(input) = self.input.clone() else {
            self.status = "Сначала выберите файл".to_string();
            return;
        };
        let Some(model) = models::find(&self.model_id) else {
            self.status = "Неизвестная модель".to_string();
            return;
        };
        if !models::is_installed(model) {
            self.status = "Сначала скачайте модель".to_string();
            return;
        }
        if paths::whisper_cli().is_none() {
            self.status = "Установите whisper.cpp: murmur tools install-whisper".to_string();
            return;
        }

        let model_path = models::path(model);
        let model_id = model.id.to_string();
        let language = self.language.clone();
        let translate = self.translate;
        let high_accuracy = self.high_accuracy;
        let threads = self.threads;
        let (tx, rx) = channel();

        self.rx = Some(rx);
        self.busy = true;
        self.progress = 0.0;
        self.status = "Подготовка...".to_string();

        let context = ctx.clone();
        std::thread::spawn(move || {
            let tx_audio = tx.clone();
            let tx_whisper = tx.clone();

            let result = (|| -> anyhow::Result<Transcript> {
                let prepared = audio::prepare(&input, |progress, status| {
                    let _ = tx_audio.send(Msg::Progress(progress * 0.10, status.to_string()));
                })?;
                let raw = whisper::transcribe(
                    &prepared.wav,
                    &whisper::Options {
                        model_path,
                        language,
                        translate,
                        high_accuracy,
                        threads,
                        prompt: String::new(),
                    },
                    |progress, status| {
                        let _ = tx_whisper
                            .send(Msg::Progress(0.10 + progress * 0.88, status.to_string()));
                    },
                )?;

                let title = input
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or("Запись")
                    .to_string();

                let mut transcript = Transcript {
                    id: murmur::library::new_id(),
                    title,
                    source_path: input.display().to_string(),
                    model: model_id,
                    language: raw.language,
                    duration: prepared.duration,
                    created_at: chrono::Local::now().to_rfc3339(),
                    segments: raw.segments,
                    analysis: None,
                    playback_path: None,
                    chess_review: None,
                };
                murmur::media::ensure_playback(&mut transcript).ok();
                let _ = murmur::library::save(&transcript);
                let _ = murmur::library::save(&transcript);
                Ok(transcript)
            })();

            match result {
                Ok(transcript) => {
                    let _ = tx.send(Msg::Done(Box::new(transcript)));
                }
                Err(error) => {
                    let _ = tx.send(Msg::Error(error.to_string()));
                }
            }
            context.request_repaint();
        });
    }

    fn start_model_download(&mut self, ctx: &egui::Context) {
        let Some(model) = models::find(&self.model_id) else {
            return;
        };
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.busy = true;
        self.progress = 0.0;
        self.status = format!("Скачивание {}", model.name);

        let context = ctx.clone();
        let model_id = model.id.to_string();
        std::thread::spawn(move || {
            let tx_progress = tx.clone();
            match models::download(model, |progress, status| {
                let _ = tx_progress.send(Msg::Progress(progress, status.to_string()));
            }) {
                Ok(_) => {
                    let _ = tx.send(Msg::ModelDone(model_id));
                }
                Err(error) => {
                    let _ = tx.send(Msg::Error(error.to_string()));
                }
            }
            context.request_repaint();
        });
    }

    fn export_transcript(&mut self) {
        let Some(transcript) = &self.transcript else {
            return;
        };
        let name = format!(
            "{}.{}",
            sanitize(&transcript.title),
            self.export_format.extension()
        );
        let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file() else {
            return;
        };
        match std::fs::write(&path, export::render(transcript, self.export_format)) {
            Ok(_) => self.status = format!("Сохранено: {}", path.display()),
            Err(error) => self.status = format!("Ошибка сохранения: {error}"),
        }
    }
}

impl eframe::App for MurmurApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        if let Some(path) = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        }) {
            self.input = Some(path);
            self.transcript = None;
            self.progress = 0.0;
            self.status = "Файл выбран".to_string();
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("Murmur");
                ui.label("локальная расшифровка");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("Rust / Windows");
                });
            });
            ui.add_space(4.0);
        });

        egui::SidePanel::left("side")
            .resizable(false)
            .default_width(330.0)
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Файл").strong());
                if let Some(path) = &self.input {
                    ui.label(
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("файл"),
                    );
                    ui.small(path.display().to_string());
                } else {
                    ui.weak("Файл не выбран");
                }
                if ui.button("Выбрать файл...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter(
                            "Аудио и видео",
                            &[
                                "mp3", "m4a", "wav", "flac", "ogg", "opus", "aac", "mp4", "mov",
                                "mkv", "webm", "avi",
                            ],
                        )
                        .pick_file()
                    {
                        self.input = Some(path);
                        self.transcript = None;
                        self.progress = 0.0;
                        self.status = "Файл выбран".to_string();
                    }
                }

                ui.separator();
                ui.label(egui::RichText::new("Модель").strong());
                let current = models::find(&self.model_id).unwrap_or(models::default_model());
                egui::ComboBox::from_id_salt("model")
                    .selected_text(format!("{} ({} МБ)", current.name, current.size_mb))
                    .show_ui(ui, |ui| {
                        for model in models::MODELS {
                            ui.selectable_value(
                                &mut self.model_id,
                                model.id.to_string(),
                                format!("{} — {} МБ", model.name, model.size_mb),
                            );
                        }
                    });
                if models::find(&self.model_id).is_some_and(models::is_installed) {
                    ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "Модель установлена");
                } else {
                    ui.colored_label(egui::Color32::YELLOW, "Модель не установлена");
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Скачать модель"))
                        .clicked()
                    {
                        self.start_model_download(ctx);
                    }
                }

                ui.separator();
                ui.label(egui::RichText::new("Язык").strong());
                egui::ComboBox::from_id_salt("language")
                    .selected_text(language_label(&self.language))
                    .show_ui(ui, |ui| {
                        for (code, label) in LANGUAGES {
                            ui.selectable_value(&mut self.language, code.to_string(), *label);
                        }
                    });
                ui.checkbox(&mut self.translate, "Перевести на английский");
                ui.checkbox(&mut self.high_accuracy, "Высокая точность (beam search)");
                ui.add(egui::Slider::new(&mut self.threads, 1..=16).text("Потоки CPU"));

                ui.separator();
                let can_transcribe = !self.busy && self.input.is_some();
                if ui
                    .add_enabled(can_transcribe, egui::Button::new("Расшифровать"))
                    .clicked()
                {
                    self.start_transcribe(ctx);
                }

                ui.separator();
                ui.label(egui::RichText::new("Экспорт").strong());
                egui::ComboBox::from_id_salt("format")
                    .selected_text(self.export_format.label())
                    .show_ui(ui, |ui| {
                        for format in export::ExportFormat::ALL {
                            ui.selectable_value(&mut self.export_format, format, format.label());
                        }
                    });
                if ui
                    .add_enabled(self.transcript.is_some(), egui::Button::new("Сохранить..."))
                    .clicked()
                {
                    self.export_transcript();
                }
            });

        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::ProgressBar::new(self.progress)
                        .show_percentage()
                        .desired_width(300.0)
                        .animate(self.busy),
                );
                ui.label(&self.status);
            });
            ui.add_space(3.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(transcript) = &self.transcript {
                ui.horizontal(|ui| {
                    ui.heading(&transcript.title);
                    ui.label(format!("{} сегментов", transcript.segments.len()));
                    if let Some(language) = &transcript.language {
                        ui.label(format!("язык: {language}"));
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        for segment in &transcript.segments {
                            ui.horizontal_wrapped(|ui| {
                                ui.monospace(export::stamp(segment.start, "."));
                                ui.label(&segment.text);
                            });
                            ui.add_space(4.0);
                        }
                    });
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label("Перетащите аудио или видео сюда\nили выберите файл слева");
                });
            }
        });
    }
}

impl Drop for MurmurApp {
    fn drop(&mut self) {
        murmur::process::kill_all();
    }
}

pub fn run() -> anyhow::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Murmur",
        options,
        Box::new(|cc| Ok(Box::new(MurmurApp::new(cc)))),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' || ch == ' ' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn language_label(code: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|(value, _)| *value == code)
        .map(|(_, label)| *label)
        .unwrap_or("Авто")
}

const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Авто"),
    ("ru", "Русский"),
    ("en", "English"),
    ("uk", "Українська"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("tr", "Türkçe"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh", "中文"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
    ("da", "Dansk"),
    ("sv", "Svenska"),
    ("fi", "Suomi"),
    ("cs", "Čeština"),
];
