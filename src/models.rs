use anyhow::{Context, Result};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug)]
pub struct WhisperModel {
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub size_mb: u32,
    pub speed: u8,
    pub quality: u8,
    pub note: &'static str,
}

pub const MODELS: &[WhisperModel] = &[
    WhisperModel {
        id: "tiny",
        name: "Tiny",
        file: "ggml-tiny.bin",
        size_mb: 75,
        speed: 5,
        quality: 1,
        note: "Мгновенно, но часто ошибается",
    },
    WhisperModel {
        id: "base",
        name: "Base",
        file: "ggml-base.bin",
        size_mb: 142,
        speed: 5,
        quality: 2,
        note: "Для черновиков и чистого звука",
    },
    WhisperModel {
        id: "small",
        name: "Small",
        file: "ggml-small.bin",
        size_mb: 466,
        speed: 4,
        quality: 3,
        note: "Хороший баланс для CPU",
    },
    WhisperModel {
        id: "large-v3-turbo-q5",
        name: "Large v3 Turbo (q5)",
        file: "ggml-large-v3-turbo-q5_0.bin",
        size_mb: 547,
        speed: 4,
        quality: 4,
        note: "Почти как Turbo, в 3 раза меньше",
    },
    WhisperModel {
        id: "large-v3-turbo",
        name: "Large v3 Turbo",
        file: "ggml-large-v3-turbo.bin",
        size_mb: 1550,
        speed: 4,
        quality: 5,
        note: "Рекомендуется — быстро и точно",
    },
    WhisperModel {
        id: "large-v3",
        name: "Large v3",
        file: "ggml-large-v3.bin",
        size_mb: 2950,
        speed: 2,
        quality: 5,
        note: "Максимальная точность, медленнее",
    },
];

pub fn default_model() -> &'static WhisperModel {
    find("small").expect("small model exists")
}

pub fn find(id: &str) -> Option<&'static WhisperModel> {
    MODELS.iter().find(|model| model.id == id)
}

pub fn path(model: &WhisperModel) -> PathBuf {
    crate::paths::models_dir().join(model.file)
}

pub fn is_installed(model: &WhisperModel) -> bool {
    path(model).is_file()
}

pub fn url(model: &WhisperModel) -> String {
    format!(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}",
        model.file
    )
}

pub fn download(model: &WhisperModel, mut progress: impl FnMut(f32, &str)) -> Result<PathBuf> {
    crate::paths::ensure_dirs()?;
    let destination = path(model);
    if destination.is_file() {
        return Ok(destination);
    }

    let temporary = destination.with_extension("part");
    let response = ureq::get(&url(model))
        .call()
        .with_context(|| format!("Не удалось скачать модель {}", model.name))?;
    let total = response
        .header("Content-Length")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);

    let mut reader = response.into_reader();
    let mut file = File::create(&temporary)?;
    let mut buffer = vec![0u8; 128 * 1024];
    let mut written = 0u64;

    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        written += read as u64;
        if total > 0 {
            progress(
                written as f32 / total as f32,
                &format!("Скачивание {}...", model.name),
            );
        }
    }

    file.flush()?;
    fs::rename(&temporary, &destination)?;
    Ok(destination)
}
