use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;

/// Pinned Windows x64 build of whisper.cpp. The `v1.9.x` tags have no binary
/// assets; the rolling `bXXXX` builds do.
pub const WHISPER_ZIP_URL: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";

pub fn install_whisper(mut progress: impl FnMut(f32, &str)) -> Result<PathBuf> {
    crate::paths::ensure_dirs()?;
    let destination = crate::paths::tools_dir().join("whisper");
    fs::create_dir_all(&destination)?;
    let archive_path = crate::paths::tools_dir().join("whisper-bin-x64.zip");

    progress(0.02, "Скачивание whisper.cpp...");
    let response = ureq::get(WHISPER_ZIP_URL)
        .call()
        .context("Не удалось скачать whisper.cpp")?;
    let total = response
        .header("Content-Length")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = response.into_reader();
    let mut file = File::create(&archive_path)?;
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
                0.02 + 0.48 * written as f32 / total as f32,
                "Скачивание whisper.cpp...",
            );
        }
    }
    file.flush()?;

    progress(0.55, "Распаковка...");
    let mut archive = zip::ZipArchive::new(File::open(&archive_path)?)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let Some(relative) = entry.enclosed_name().map(|path| path.to_path_buf()) else {
            continue;
        };
        let output = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&output)?;
        } else {
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut outfile = File::create(&output)?;
            std::io::copy(&mut entry, &mut outfile)?;
        }
    }

    progress(0.95, "Поиск whisper-cli...");
    let cli = crate::paths::find_recursive(&destination, "whisper-cli.exe")
        .context("В архиве whisper.cpp не найден whisper-cli.exe")?;

    let _ = fs::remove_file(&archive_path);
    progress(1.0, "whisper.cpp установлен");
    Ok(cli)
}

pub fn check() -> Result<()> {
    let whisper = crate::paths::whisper_cli();
    let ffmpeg = crate::paths::ffmpeg();

    match whisper {
        Some(path) => println!("whisper-cli: {}", path.display()),
        None => println!("whisper-cli: не установлен (murmur tools install-whisper)"),
    }

    let mut cmd = std::process::Command::new(&ffmpeg);
    cmd.arg("-version");
    crate::paths::hide_console(&mut cmd);
    match cmd.output() {
        Ok(output) if output.status.success() => {
            let first = String::from_utf8_lossy(&output.stdout);
            println!(
                "ffmpeg: {} ({})",
                ffmpeg.display(),
                first.lines().next().unwrap_or("")
            );
        }
        _ => bail!("ffmpeg не найден. Установите FFmpeg и добавьте его в PATH."),
    }

    Ok(())
}
