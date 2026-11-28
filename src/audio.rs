use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub struct PreparedAudio {
    pub wav: PathBuf,
    pub duration: Option<f64>,
    pub has_video: bool,
}

pub fn prepare(input: &Path, mut progress: impl FnMut(f32, &str)) -> Result<PreparedAudio> {
    if !input.is_file() {
        bail!("Файл не найден: {}", input.display());
    }
    crate::paths::ensure_dirs()?;

    let stem = input
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("audio");
    let safe: String = stem
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let wav = crate::paths::temp_dir().join(format!("{safe}-16k.wav"));

    progress(0.02, "Подготовка аудио...");

    let mut cmd = std::process::Command::new(crate::paths::ffmpeg());
    cmd.arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-i")
        .arg(input)
        .arg("-vn")
        .arg("-ac")
        .arg("1")
        .arg("-ar")
        .arg("16000")
        .arg("-c:a")
        .arg("pcm_s16le")
        .arg(&wav);
    crate::paths::hide_console(&mut cmd);

    let output = crate::process::output(cmd)
        .context("Не удалось запустить ffmpeg. Установите FFmpeg и добавьте его в PATH.")?;
    if !output.status.success() {
        bail!(
            "ffmpeg не смог извлечь аудио: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    progress(0.10, "Аудио готово");

    let duration = probe_duration(input).ok();
    let has_video = probe_has_video(input).unwrap_or(false);

    Ok(PreparedAudio {
        wav,
        duration,
        has_video,
    })
}

pub fn probe_duration(input: &Path) -> Result<f64> {
    let mut cmd = std::process::Command::new(crate::paths::ffprobe());
    cmd.arg("-v")
        .arg("error")
        .arg("-show_entries")
        .arg("format=duration")
        .arg("-of")
        .arg("default=nw=1:nk=1")
        .arg(input)
        .stdin(Stdio::null());
    crate::paths::hide_console(&mut cmd);
    let output = crate::process::output(cmd)?;
    if !output.status.success() {
        bail!("ffprobe не смог определить длительность");
    }
    let value = String::from_utf8_lossy(&output.stdout);
    value
        .trim()
        .parse::<f64>()
        .context("ffprobe вернул не число")
}

pub fn probe_has_video(input: &Path) -> Result<bool> {
    let mut cmd = std::process::Command::new(crate::paths::ffprobe());
    cmd.arg("-v")
        .arg("error")
        .arg("-select_streams")
        .arg("v:0")
        .arg("-show_entries")
        .arg("stream=codec_type")
        .arg("-of")
        .arg("csv=p=0")
        .arg(input)
        .stdin(Stdio::null());
    crate::paths::hide_console(&mut cmd);
    let output = crate::process::output(cmd)?;
    Ok(String::from_utf8_lossy(&output.stdout).contains("video"))
}
