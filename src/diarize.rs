use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tract_onnx::prelude::*;

use crate::transcript::Segment;

/// Reads the 16 kHz mono PCM WAV produced by `audio::prepare`.
struct Wav {
    samples: Vec<i16>,
    sample_rate: f64,
}

pub const SPEAKER_MODEL_URL: &str =
    "https://huggingface.co/kenrunio/transcriber-speaker-onnx/resolve/main/ecapa-any-length.onnx";
pub const SPEAKER_MODEL_SHA256: &str =
    "700b63064ee98981186f59f247d28e56f7f6ab265d8b50ebb450db5a8ce21dc7";

pub fn model_candidates() -> Vec<PathBuf> {
    let mut candidates = vec![crate::paths::tools_dir()
        .join("diarization")
        .join("ecapa.onnx")];
    let exe = crate::paths::exe_dir();
    candidates.push(exe.join("resources").join("diarization").join("ecapa.onnx"));
    candidates.push(exe.join("diarization").join("ecapa.onnx"));
    candidates
}

pub fn model_path() -> Option<PathBuf> {
    model_candidates().into_iter().find(|path| path.is_file())
}

pub fn model_installed() -> bool {
    model_path().is_some()
}

pub fn install_model(mut progress: impl FnMut(f32, &str)) -> Result<PathBuf> {
    if let Some(path) = model_path() {
        progress(1.0, "Модель спикеров уже установлена");
        return Ok(path);
    }
    crate::paths::ensure_dirs()?;
    let directory = crate::paths::tools_dir().join("diarization");
    fs::create_dir_all(&directory)?;
    let destination = directory.join("ecapa.onnx");
    let temporary = directory.join("ecapa.onnx.part");

    progress(0.01, "Скачивание модели спикеров...");
    let response = ureq::get(SPEAKER_MODEL_URL)
        .timeout(std::time::Duration::from_secs(900))
        .call()
        .context("Не удалось скачать модель спикеров")?;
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
                0.01 + 0.97 * written as f32 / total as f32,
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
    if digest != SPEAKER_MODEL_SHA256 {
        let _ = fs::remove_file(&temporary);
        bail!("Контрольная сумма модели спикеров не совпала");
    }
    let _ = fs::remove_file(&destination);
    fs::rename(&temporary, &destination)?;
    progress(1.0, "Модель спикеров установлена");
    Ok(destination)
}

struct WindowEmbedding {
    segment: usize,
    embedding: Vec<f32>,
}

/// Neural speaker diarization with ECAPA-TDNN embeddings.
/// `requested` is None for automatic count, or Some(1..=6).
pub fn assign_neural(
    path: &Path,
    segments: &mut [Segment],
    requested: Option<usize>,
    mut progress: impl FnMut(f32, &str),
) -> Result<bool> {
    if segments.len() < 2 {
        return Ok(false);
    }
    progress(0.02, "Загрузка модели спикеров...");
    let model_path = model_path().context("Модель спикеров не установлена")?;
    let wav = read_wav(path)?;
    let model = tract_onnx::onnx()
        .model_for_path(&model_path)
        .with_context(|| format!("Не удалось загрузить {}", model_path.display()))?
        .into_optimized()?
        .into_runnable()?;
    progress(0.10, "Определение спикеров...");

    let total = segments.len().max(1);
    let mut windows: Vec<WindowEmbedding> = Vec::new();

    for (index, segment) in segments.iter().enumerate() {
        let from = (segment.start * wav.sample_rate) as usize;
        let to = ((segment.end * wav.sample_rate) as usize).min(wav.samples.len());
        let length = to.saturating_sub(from);
        if length >= (wav.sample_rate * 0.35) as usize {
            let window = (wav.sample_rate * 2.5) as usize;
            let hop = (wav.sample_rate * 1.25) as usize;
            let starts: Vec<usize> = if length <= window {
                vec![from + (length - window.min(length)) / 2]
            } else {
                let last = to - window;
                let mut starts = Vec::new();
                let mut at = from;
                while at + window <= to && starts.len() < 5 {
                    starts.push(at);
                    at += hop.max(1);
                }
                if starts.last().copied() != Some(last) {
                    starts.push(last);
                }
                starts
            };
            for start in starts {
                let samples: Vec<f32> = wav.samples[start..start + window.min(to - start)]
                    .iter()
                    .map(|value| *value as f32 / 32768.0)
                    .collect();
                if let Ok(embedding) = embed(&model, samples) {
                    windows.push(WindowEmbedding {
                        segment: index,
                        embedding,
                    });
                }
            }
        }
        progress(
            0.10 + 0.80 * (index + 1) as f32 / total as f32,
            "Определение спикеров...",
        );
    }

    if windows.len() < 2 {
        return Ok(false);
    }

    if requested == Some(1) {
        for segment in segments.iter_mut() {
            segment.speaker = None;
        }
        progress(1.0, "Один спикер");
        return Ok(false);
    }

    let labels = match requested {
        Some(count) if count >= 2 => {
            if count > windows.len() {
                return Ok(false);
            }
            cluster_windows(&windows, count, false)
        }
        _ => auto_cluster(&windows),
    };
    let Some(labels) = labels else {
        return Ok(false);
    };

    let mut per_segment: Vec<Vec<usize>> = vec![Vec::new(); segments.len()];
    for (window, label) in windows.iter().zip(labels.iter()) {
        per_segment[window.segment].push(*label);
    }
    for (index, labels) in per_segment.iter().enumerate() {
        if labels.is_empty() {
            continue;
        }
        let mut counts: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for label in labels {
            *counts.entry(*label).or_default() += 1;
        }
        if let Some((label, _)) = counts.into_iter().max_by_key(|(_, count)| *count) {
            segments[index].speaker = Some(label as u32);
        }
    }

    // Number speakers in order of their first appearance in the recording.
    let mut order: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    for segment in segments.iter_mut() {
        if let Some(speaker) = segment.speaker {
            let next = order.len() as u32;
            let label = *order.entry(speaker).or_insert(next);
            segment.speaker = Some(label);
        }
    }

    progress(1.0, "Спикеры определены");
    Ok(true)
}

fn cluster_windows(
    windows: &[WindowEmbedding],
    count: usize,
    enforce_separation: bool,
) -> Option<Vec<usize>> {
    if count == 0 || count > windows.len() {
        return None;
    }
    let mut centers: Vec<Vec<f32>> = Vec::with_capacity(count);
    centers.push(windows[0].embedding.clone());
    while centers.len() < count {
        let next = windows
            .iter()
            .min_by(|left, right| {
                let left_score = centers
                    .iter()
                    .map(|center| dot(&left.embedding, center))
                    .fold(f32::MIN, f32::max);
                let right_score = centers
                    .iter()
                    .map(|center| dot(&right.embedding, center))
                    .fold(f32::MIN, f32::max);
                left_score
                    .partial_cmp(&right_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?
            .embedding
            .clone();
        centers.push(next);
    }

    let mut labels = vec![0usize; windows.len()];
    for _ in 0..24 {
        let mut sums = vec![vec![0.0f32; 192]; count];
        let mut counts = vec![0usize; count];
        for (index, window) in windows.iter().enumerate() {
            let label = centers
                .iter()
                .enumerate()
                .max_by(|(_, left), (_, right)| {
                    dot(&window.embedding, left)
                        .partial_cmp(&dot(&window.embedding, right))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(label, _)| label)
                .unwrap_or(0);
            labels[index] = label;
            counts[label] += 1;
            for (value, sum) in window.embedding.iter().zip(sums[label].iter_mut()) {
                *sum += value;
            }
        }
        if counts.iter().any(|count| *count == 0) {
            return None;
        }
        for label in 0..count {
            let norm = sums[label]
                .iter()
                .map(|value| value * value)
                .sum::<f32>()
                .sqrt()
                .max(1e-6);
            for (value, sum) in centers[label].iter_mut().zip(sums[label].iter()) {
                *value = sum / norm;
            }
        }
    }

    if enforce_separation && count >= 2 {
        let mut minimum = f32::MAX;
        for left in 0..count {
            for right in left + 1..count {
                minimum = minimum.min(dot(&centers[left], &centers[right]));
            }
        }
        if minimum > 0.70 {
            return None;
        }
    }
    Some(labels)
}

fn auto_cluster(windows: &[WindowEmbedding]) -> Option<Vec<usize>> {
    let max = (windows.len() / 3).clamp(2, 6).min(windows.len() / 2);
    if max < 2 {
        return None;
    }
    let mut best: Option<(f32, Vec<usize>)> = None;
    for count in 2..=max {
        let Some(labels) = cluster_windows(windows, count, true) else {
            continue;
        };
        let mut sizes = vec![0usize; count];
        for label in &labels {
            sizes[*label] += 1;
        }
        if sizes.iter().any(|size| *size < 2) {
            continue;
        }
        let score = silhouette(windows, &labels, count) - 0.03 * (count - 2) as f32;
        if score < 0.18 {
            continue;
        }
        if best.as_ref().map(|(best, _)| score > *best).unwrap_or(true) {
            best = Some((score, labels));
        }
    }
    best.map(|(_, labels)| labels)
}

fn silhouette(windows: &[WindowEmbedding], labels: &[usize], count: usize) -> f32 {
    if count < 2 {
        return 0.0;
    }
    let mut total = 0.0f32;
    for (index, window) in windows.iter().enumerate() {
        let own = labels[index];
        let mut own_sum = 0.0;
        let mut own_count = 0usize;
        let mut other = vec![(0.0f32, 0usize); count];
        for (other_index, other_window) in windows.iter().enumerate() {
            if index == other_index {
                continue;
            }
            let distance = 1.0 - dot(&window.embedding, &other_window.embedding);
            let label = labels[other_index];
            if label == own {
                own_sum += distance;
                own_count += 1;
            } else {
                other[label].0 += distance;
                other[label].1 += 1;
            }
        }
        let a = if own_count > 0 {
            own_sum / own_count as f32
        } else {
            0.0
        };
        let b = other
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(sum, count)| sum / *count as f32)
            .fold(f32::MAX, f32::min);
        if b.is_finite() {
            total += (b - a) / a.max(b).max(1e-6);
        }
    }
    total / windows.len() as f32
}

fn embed(model: &std::sync::Arc<TypedRunnableModel>, samples: Vec<f32>) -> Result<Vec<f32>> {
    let length = samples.len();
    let wav = tract_ndarray::Array2::from_shape_vec((1, length), samples)?;
    let lens = tract_ndarray::Array1::from_vec(vec![1.0f32]);
    let outputs = model.run(tvec!(wav.into_tensor().into(), lens.into_tensor().into()))?;
    let view = outputs[0].to_plain_array_view::<f32>()?;
    let mut embedding: Vec<f32> = view.iter().copied().collect();
    let norm = embedding
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt()
        .max(1e-6);
    for value in &mut embedding {
        *value /= norm;
    }
    Ok(embedding)
}

fn dot(left: &[f32], right: &[f32]) -> f32 {
    left.iter()
        .zip(right.iter())
        .map(|(a, b)| a * b)
        .sum::<f32>()
        .clamp(-1.0, 1.0)
}

pub fn assign_best(
    path: &Path,
    segments: &mut [Segment],
    requested: Option<usize>,
    mut progress: impl FnMut(f32, &str),
) -> bool {
    if crate::sherpa::installed() {
        match crate::sherpa::assign(path, segments, requested, &mut progress) {
            Ok(true) => {
                progress(1.0, "Спикеры определены");
                return true;
            }
            Ok(false) => {}
            Err(error) => {
                eprintln!("Диаризация sherpa: {error}");
            }
        }
    }
    if model_installed() {
        match assign_neural(path, segments, requested, &mut progress) {
            Ok(labeled) => {
                progress(1.0, "Спикеры определены");
                return labeled;
            }
            Err(error) => {
                eprintln!("Диаризация: {error}");
            }
        }
    }
    if requested == Some(1) || matches!(requested, Some(count) if count > 2) {
        for segment in segments.iter_mut() {
            segment.speaker = None;
        }
        progress(1.0, "Спикеры не разделены");
        return false;
    }
    let ok =
        assign(path, segments).is_ok() && segments.iter().any(|segment| segment.speaker.is_some());
    progress(1.0, "Спикеры определены");
    ok
}

/// Pulls segment boundaries to the nearest speech energy so subtitles do not
/// start before the voice. Word times move with the segment.
pub fn align_segments(path: &Path, segments: &mut [Segment]) -> Result<()> {
    let wav = read_wav(path)?;
    let frame = (wav.sample_rate * 0.02).max(1.0) as usize;
    if wav.samples.len() < frame * 4 {
        return Ok(());
    }
    let rms: Vec<f32> = wav
        .samples
        .chunks(frame)
        .map(|chunk| {
            let sum: f64 = chunk
                .iter()
                .map(|value| (*value as f64 / 32768.0).powi(2))
                .sum();
            (sum / chunk.len() as f64).sqrt() as f32
        })
        .collect();
    let mut sorted = rms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let floor = sorted[sorted.len() / 10].max(0.002);

    for segment in segments.iter_mut() {
        if segment.end <= segment.start {
            continue;
        }
        let start_frame = (segment.start / 0.02).max(0.0) as usize;
        let end_frame = ((segment.end / 0.02).ceil() as usize).min(rms.len());
        if start_frame >= end_frame {
            continue;
        }
        let peak = rms[start_frame..end_frame]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        if peak < 0.006 {
            continue;
        }
        let threshold = (peak * 0.25).max(floor * 3.0).max(0.006);

        let search_start = segment.start.max(0.0);
        let search_end = (segment.start + 1.0).min(segment.end - 0.05);
        let from = (search_start / 0.02) as usize;
        let to = (search_end / 0.02).ceil() as usize;
        let mut new_start = segment.start;
        if from < to.min(rms.len()) {
            let limit = to.min(rms.len());
            for index in from..limit {
                let voiced = rms[index] >= threshold
                    && (index + 1 >= rms.len() || rms[index + 1] >= threshold * 0.7)
                    && (index + 2 >= rms.len() || rms[index + 2] >= threshold * 0.7);
                if voiced {
                    new_start = (index as f64 * 0.02 - 0.02).max(0.0);
                    break;
                }
            }
        }
        if new_start - segment.start > 1.0 {
            new_start = segment.start;
        }

        let search_end_to = (segment.end + 0.2).min(rms.len() as f64 * 0.02);
        let search_end_from = (segment.end - 0.4).max(new_start + 0.15);
        let from = (search_end_from.max(0.0) / 0.02) as usize;
        let to = (search_end_to / 0.02).ceil() as usize;
        let mut new_end = segment.end;
        if from < to.min(rms.len()) {
            let limit = to.min(rms.len());
            for index in (from..limit).rev() {
                let voiced =
                    rms[index] >= threshold && (index == 0 || rms[index - 1] >= threshold * 0.7);
                if voiced {
                    new_end = ((index as f64 * 0.02) + 0.08)
                        .min(wav.samples.len() as f64 / wav.sample_rate);
                    break;
                }
            }
        }
        if segment.end - new_end > 0.4 {
            new_end = segment.end;
        }
        if new_end <= new_start + 0.2 {
            continue;
        }

        let start_delta = new_start - segment.start;
        let end_delta = new_end - segment.end;
        if let Some(words) = &mut segment.words {
            for word in words {
                word.start = (word.start + start_delta).clamp(new_start, new_end);
                word.end = (word.end + end_delta).clamp(word.start, new_end);
            }
        }
        segment.start = new_start;
        segment.end = new_end;
    }
    Ok(())
}

pub fn assign(path: &Path, segments: &mut [Segment]) -> Result<()> {
    if segments.len() < 4 {
        return Ok(());
    }
    let wav = read_wav(path)?;
    let mut pitches: Vec<Option<f64>> = Vec::with_capacity(segments.len());
    for segment in segments.iter() {
        let from = (segment.start * wav.sample_rate) as usize;
        let to = (segment.end * wav.sample_rate) as usize;
        if from >= wav.samples.len() || to <= from {
            pitches.push(None);
            continue;
        }
        let end = to
            .min(wav.samples.len())
            .min(from + (wav.sample_rate * 3.0) as usize);
        pitches.push(median_pitch(
            &wav.samples[from..end],
            wav.sample_rate as usize,
        ));
    }

    let voiced: Vec<(usize, f64)> = pitches
        .iter()
        .enumerate()
        .filter_map(|(index, pitch)| pitch.map(|value| (index, value)))
        .collect();
    if voiced.len() < 4 {
        return Ok(());
    }

    let min = voiced
        .iter()
        .map(|(_, value)| *value)
        .fold(f64::MAX, f64::min);
    let max = voiced
        .iter()
        .map(|(_, value)| *value)
        .fold(f64::MIN, f64::max);
    if max - min < 15.0 {
        return Ok(());
    }
    let mut low = min;
    let mut high = max;
    for _ in 0..12 {
        let mut low_sum = 0.0;
        let mut low_count = 0usize;
        let mut high_sum = 0.0;
        let mut high_count = 0usize;
        for (_, value) in &voiced {
            if (value - low).abs() <= (value - high).abs() {
                low_sum += value;
                low_count += 1;
            } else {
                high_sum += value;
                high_count += 1;
            }
        }
        if low_count == 0 || high_count == 0 {
            return Ok(());
        }
        let next_low = low_sum / low_count as f64;
        let next_high = high_sum / high_count as f64;
        if (next_low - low).abs() < 0.1 && (next_high - high).abs() < 0.1 {
            break;
        }
        low = next_low;
        high = next_high;
    }
    if (high - low).abs() < 25.0 {
        return Ok(());
    }

    let mut low_sq = 0.0;
    let mut high_sq = 0.0;
    let mut low_count = 0usize;
    let mut high_count = 0usize;
    for (_, value) in &voiced {
        if (value - low).abs() <= (value - high).abs() {
            low_sq += (value - low) * (value - low);
            low_count += 1;
        } else {
            high_sq += (value - high) * (value - high);
            high_count += 1;
        }
    }
    if low_count < 2 || high_count < 2 {
        return Ok(());
    }
    let spread = ((low_sq / low_count as f64) + (high_sq / high_count as f64))
        .sqrt()
        .max(10.0);
    if (high - low).abs() < 2.0 * spread {
        return Ok(());
    }

    let first_is_low = {
        let (_, first) = voiced[0];
        (first - low).abs() <= (first - high).abs()
    };
    for (index, value) in pitches.iter().enumerate() {
        let Some(value) = value else { continue };
        let is_low = (value - low).abs() <= (value - high).abs();
        let speaker = if is_low == first_is_low { 0 } else { 1 };
        segments[index].speaker = Some(speaker);
    }

    Ok(())
}

fn median_pitch(samples: &[i16], sample_rate: usize) -> Option<f64> {
    const FRAME: usize = 1024;
    if samples.len() < FRAME {
        return None;
    }
    let hop = FRAME;
    let min_lag = sample_rate / 320;
    let max_lag = sample_rate / 80;
    let mut pitches = Vec::new();

    for chunk in samples.chunks(hop) {
        if chunk.len() < FRAME {
            break;
        }
        let frame = &chunk[..FRAME];
        let energy: f64 = frame
            .iter()
            .map(|value| (*value as f64) * (*value as f64))
            .sum::<f64>()
            / FRAME as f64;
        if energy < 400.0 {
            continue;
        }
        let mean = frame.iter().map(|value| *value as f64).sum::<f64>() / FRAME as f64;
        let centered: Vec<f64> = frame.iter().map(|value| *value as f64 - mean).collect();
        let zero: f64 = centered.iter().map(|value| value * value).sum();
        if zero <= 1.0 {
            continue;
        }

        let mut best_lag = 0usize;
        let mut best = 0.0f64;
        for lag in min_lag..=max_lag {
            let mut sum = 0.0;
            for index in 0..FRAME - lag {
                sum += centered[index] * centered[index + lag];
            }
            let normalized = sum / zero;
            if normalized > best {
                best = normalized;
                best_lag = lag;
            }
        }
        if best > 0.35 && best_lag > 0 {
            pitches.push(sample_rate as f64 / best_lag as f64);
        }
    }

    if pitches.len() < 2 {
        return None;
    }
    pitches.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    Some(pitches[pitches.len() / 2])
}

fn read_wav(path: &Path) -> Result<Wav> {
    let bytes =
        std::fs::read(path).with_context(|| format!("Не удалось прочитать {}", path.display()))?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("Ожидался WAV-файл");
    }
    let mut position = 12usize;
    let mut sample_rate = 16_000f64;
    let mut channels = 1u16;
    let mut bits = 16u16;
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
        if id == b"fmt " && size >= 16 {
            channels = u16::from_le_bytes([bytes[start + 2], bytes[start + 3]]);
            sample_rate = u32::from_le_bytes([
                bytes[start + 4],
                bytes[start + 5],
                bytes[start + 6],
                bytes[start + 7],
            ]) as f64;
            bits = u16::from_le_bytes([bytes[start + 14], bytes[start + 15]]);
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        position = start + size + (size & 1);
    }

    let data = data.context("В WAV нет данных")?;
    if channels != 1 || bits != 16 {
        bail!("Ожидался моно PCM16 WAV");
    }
    let samples = data
        .chunks_exact(2)
        .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    Ok(Wav {
        samples,
        sample_rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_pitch_of_sine_wave() {
        let sample_rate = 16_000usize;
        let samples: Vec<i16> = (0..16_000)
            .map(|index| {
                let value =
                    (index as f64 * 2.0 * std::f64::consts::PI * 150.0 / sample_rate as f64).sin();
                (value * 8000.0) as i16
            })
            .collect();
        let pitch = median_pitch(&samples, sample_rate).unwrap();
        assert!((pitch - 150.0).abs() < 8.0, "pitch was {pitch}");
    }

    #[test]
    fn splits_two_pitches() {
        let sample_rate = 16_000usize;
        let make = |frequency: f64| -> Vec<i16> {
            (0..16_000)
                .map(|index| {
                    let value = (index as f64 * 2.0 * std::f64::consts::PI * frequency
                        / sample_rate as f64)
                        .sin();
                    (value * 8000.0) as i16
                })
                .collect()
        };
        assert!((median_pitch(&make(120.0), sample_rate).unwrap() - 120.0).abs() < 8.0);
        assert!((median_pitch(&make(220.0), sample_rate).unwrap() - 220.0).abs() < 10.0);
    }

    #[test]
    fn assigns_speakers_from_wav() {
        let sample_rate = 16_000u32;
        let mut samples: Vec<i16> = Vec::new();
        for frequency in [120.0, 220.0, 120.0, 220.0] {
            for index in 0..sample_rate / 2 {
                let value = (index as f64 * 2.0 * std::f64::consts::PI * frequency
                    / sample_rate as f64)
                    .sin();
                samples.push((value * 8000.0) as i16);
            }
        }

        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((36 + samples.len() * 2) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&((samples.len() * 2) as u32).to_le_bytes());
        for sample in &samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }

        let path = crate::paths::temp_dir().join("diarize-test.wav");
        std::fs::write(&path, bytes).unwrap();
        let mut segments: Vec<Segment> = (0..4)
            .map(|index| Segment {
                start: index as f64 * 0.5,
                end: index as f64 * 0.5 + 0.5,
                text: format!("segment {index}"),
                speaker: None,
                words: None,
            })
            .collect();
        assign(&path, &mut segments).unwrap();
        assert_eq!(segments[0].speaker, Some(0));
        assert_eq!(segments[1].speaker, Some(1));
        assert_eq!(segments[2].speaker, Some(0));
        assert_eq!(segments[3].speaker, Some(1));
    }
}
