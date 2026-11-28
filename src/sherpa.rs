use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig,
    SpeakerEmbeddingExtractorConfig,
};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::transcript::Segment;

const SEG_URL: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-pyannote-segmentation-3-0/resolve/main/model.onnx";
const SEG_SHA: &str = "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079";
const EMB_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/nemo_en_titanet_small.onnx";
const EMB_SHA: &str = "ad4a1802485d8b34c722d2a9d04249662f2ece5d28a7a039063ca22f515a789e";

pub fn model_dir() -> PathBuf {
    crate::paths::tools_dir().join("diarization")
}

pub fn paths() -> (PathBuf, PathBuf) {
    (
        model_dir().join("segmentation.onnx"),
        model_dir().join("titanet.onnx"),
    )
}

pub fn installed() -> bool {
    let (seg, emb) = paths();
    seg.is_file() && emb.is_file()
}

pub fn install(mut progress: impl FnMut(f32, &str)) -> Result<()> {
    crate::paths::ensure_dirs()?;
    let directory = model_dir();
    std::fs::create_dir_all(&directory)?;
    let (seg, emb) = paths();
    if !seg.is_file() {
        download(SEG_URL, &seg, SEG_SHA, |value, status| {
            progress(value * 0.35, status)
        })?;
    }
    if !emb.is_file() {
        download(EMB_URL, &emb, EMB_SHA, |value, status| {
            progress(0.35 + value * 0.62, status)
        })?;
    }
    progress(1.0, "Модель спикеров установлена");
    Ok(())
}

fn download(
    url: &str,
    destination: &Path,
    expected: &str,
    mut progress: impl FnMut(f32, &str),
) -> Result<()> {
    let temporary = destination.with_extension("part");
    progress(0.01, "Скачивание модели спикеров...");
    let response = ureq::get(url)
        .timeout(std::time::Duration::from_secs(900))
        .call()
        .with_context(|| format!("Не удалось скачать {url}"))?;
    let total = response
        .header("Content-Length")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = response.into_reader();
    let mut file = File::create(&temporary)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut written = 0u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        hasher.update(&buffer[..read]);
        written += read as u64;
        if total > 0 {
            progress(
                written as f32 / total as f32,
                "Скачивание модели спикеров...",
            );
        }
    }
    file.flush()?;
    drop(file);
    let digest = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if digest != expected {
        let _ = std::fs::remove_file(&temporary);
        bail!("Контрольная сумма модели спикеров не совпала");
    }
    let _ = std::fs::remove_file(destination);
    std::fs::rename(&temporary, destination)?;
    Ok(())
}

/// True speaker diarization with pyannote segmentation and Titanet embeddings.
pub fn assign(
    path: &Path,
    segments: &mut [Segment],
    requested: Option<usize>,
    mut progress: impl FnMut(f32, &str),
) -> Result<bool> {
    if segments.len() < 2 || requested == Some(1) {
        if requested == Some(1) {
            for segment in segments.iter_mut() {
                segment.speaker = None;
            }
        }
        return Ok(false);
    }
    let (seg_model, emb_model) = paths();
    if !seg_model.is_file() || !emb_model.is_file() {
        bail!("Модель спикеров не установлена");
    }
    progress(0.05, "Загрузка модели спикеров...");
    let config = OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                model: Some(seg_model.display().to_string()),
                window_shift_ratio: 0.1,
            },
            num_threads: 4,
            debug: false,
            provider: Some("cpu".to_string()),
        },
        embedding: SpeakerEmbeddingExtractorConfig {
            model: Some(emb_model.display().to_string()),
            num_threads: 4,
            debug: false,
            provider: Some("cpu".to_string()),
        },
        clustering: FastClusteringConfig {
            num_clusters: requested.map(|value| value as i32).unwrap_or(-1),
            threshold: 0.5,
            compute_confidence: false,
        },
        min_duration_on: 0.3,
        min_duration_off: 0.5,
    };
    let diarizer =
        OfflineSpeakerDiarization::create(&config).context("Не удалось создать диаризатор")?;
    progress(0.20, "Поиск голосов...");
    let wav = read_wav(path)?;
    let samples: Vec<f32> = wav
        .samples
        .iter()
        .map(|value| *value as f32 / 32768.0)
        .collect();
    let result = diarizer
        .process(&samples)
        .context("Диаризация не вернула результат")?;
    let turns = result.sort_by_start_time();
    if turns.is_empty() {
        return Ok(false);
    }
    progress(0.85, "Назначение спикеров...");
    let mut mapping = std::collections::HashMap::<i32, u32>::new();
    let mut last: Option<u32> = None;
    for segment in segments.iter_mut() {
        let mut best: Option<(f32, i32)> = None;
        for turn in &turns {
            let overlap =
                (turn.end as f64).min(segment.end) - (turn.start as f64).max(segment.start);
            if overlap > 0.0
                && best
                    .map(|(score, _)| overlap as f32 > score)
                    .unwrap_or(true)
            {
                best = Some((overlap as f32, turn.speaker));
            }
        }
        let speaker = if let Some((_, speaker)) = best {
            let next = mapping.len() as u32;
            Some(*mapping.entry(speaker).or_insert(next))
        } else {
            last
        };
        segment.speaker = speaker;
        last = speaker;
    }
    progress(1.0, "Спикеры определены");
    Ok(segments.iter().any(|segment| segment.speaker.is_some()))
}

struct Wav {
    samples: Vec<i16>,
}

fn read_wav(path: &Path) -> Result<Wav> {
    let bytes = std::fs::read(path)?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("Ожидался WAV-файл");
    }
    let mut position = 12usize;
    let mut data: Option<&[u8]> = None;
    while position + 8 <= bytes.len() {
        let id = &bytes[position..position + 4];
        let size = u32::from_le_bytes([
            bytes[position + 4],
            bytes[position + 5],
            bytes[position + 6],
            bytes[position + 7],
        ]) as usize;
        let start = position + 8;
        let end = start.saturating_add(size).min(bytes.len());
        if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        position = start + size + (size & 1);
    }
    let data = data.context("В WAV нет данных")?;
    Ok(Wav {
        samples: data
            .chunks_exact(2)
            .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
            .collect(),
    })
}
