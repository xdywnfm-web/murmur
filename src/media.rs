use anyhow::{bail, Context, Result};
use std::path::PathBuf;

use crate::transcript::Transcript;

pub fn playback_path(transcript: &Transcript) -> Option<PathBuf> {
    transcript
        .playback_path
        .as_ref()
        .map(PathBuf::from)
        .filter(|path| path.is_file())
}

/// Makes a self-contained AAC copy so playback never depends on the original
/// download staying in place, its codec, or its file name.
pub fn ensure_playback(transcript: &mut Transcript) -> Result<PathBuf> {
    if let Some(path) = playback_path(transcript) {
        return Ok(path);
    }
    let source = PathBuf::from(&transcript.source_path);
    if !source.is_file() {
        bail!("Исходный файл не найден: {}", source.display());
    }
    crate::paths::ensure_dirs()?;
    let safe_id: String = transcript
        .id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let output = crate::paths::media_dir().join(format!(
        "{}.m4a",
        if safe_id.is_empty() {
            "recording"
        } else {
            &safe_id
        }
    ));

    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .arg("-i")
        .arg(&source)
        .args([
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-movflags",
            "+faststart",
        ])
        .arg(&output)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    crate::paths::hide_console(&mut command);
    let result =
        crate::process::output(command).context("Не удалось подготовить звук для плеера")?;
    if !result.status.success() || !output.is_file() {
        bail!(
            "Не удалось подготовить звук: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
    }
    transcript.playback_path = Some(output.display().to_string());
    Ok(output)
}

pub fn remove_playback(id: &str) {
    let safe_id: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe_id.is_empty() {
        return;
    }
    let _ = std::fs::remove_file(crate::paths::media_dir().join(format!("{safe_id}.m4a")));
}
