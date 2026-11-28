use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::time::SystemTime;

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const SUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";

pub fn binary() -> Option<PathBuf> {
    let candidates = [
        crate::paths::tools_dir().join("yt-dlp").join("yt-dlp.exe"),
        crate::paths::exe_dir().join("yt-dlp.exe"),
        crate::paths::exe_dir().join("bin").join("yt-dlp.exe"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

pub fn install(mut progress: impl FnMut(f32, &str)) -> Result<PathBuf> {
    crate::paths::ensure_dirs()?;
    let directory = crate::paths::tools_dir().join("yt-dlp");
    fs::create_dir_all(&directory)?;
    let destination = directory.join("yt-dlp.exe");
    let temporary = directory.join("yt-dlp.exe.part");

    progress(0.02, "Проверка контрольной суммы...");
    let sums = ureq::get(SUMS_URL)
        .timeout(std::time::Duration::from_secs(30))
        .call()
        .context("Не удалось получить SHA2-256SUMS yt-dlp")?
        .into_string()?;
    let expected = sums
        .lines()
        .find(|line| line.ends_with("yt-dlp.exe"))
        .and_then(|line| line.split_whitespace().next())
        .map(|value| value.to_lowercase())
        .context("В SHA2-256SUMS нет yt-dlp.exe")?;

    progress(0.05, "Скачивание yt-dlp...");
    let response = ureq::get(YTDLP_URL)
        .timeout(std::time::Duration::from_secs(300))
        .call()
        .context("Не удалось скачать yt-dlp")?;
    let total = response
        .header("Content-Length")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = response.into_reader();
    let mut file = File::create(&temporary)?;
    let mut buffer = vec![0u8; 128 * 1024];
    let mut written = 0u64;
    let mut hasher = Sha256::new();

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
                0.05 + 0.9 * written as f32 / total as f32,
                "Скачивание yt-dlp...",
            );
        }
    }
    file.flush()?;

    let digest = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if digest != expected {
        let _ = fs::remove_file(&temporary);
        bail!("Контрольная сумма yt-dlp не совпала");
    }

    let _ = fs::remove_file(&destination);
    fs::rename(&temporary, &destination)?;
    progress(1.0, "yt-dlp установлен");
    Ok(destination)
}

pub fn download(
    url: &str,
    audio_only: bool,
    mut progress: impl FnMut(f32, &str),
) -> Result<PathBuf> {
    let binary = binary().context("yt-dlp не установлен")?;
    crate::paths::ensure_dirs()?;
    let folder = dirs::download_dir()
        .unwrap_or_else(crate::paths::data_dir)
        .join("Murmur");
    fs::create_dir_all(&folder)?;
    let info_file = crate::paths::temp_dir().join(format!("ytdlp-{}.txt", uuid::Uuid::new_v4()));
    let _ = fs::remove_file(&info_file);
    let started = SystemTime::now();

    let mut command = std::process::Command::new(binary);
    command
        .arg("--newline")
        .arg("--encoding")
        .arg("utf-8")
        .arg("--no-warnings")
        .arg("--no-mtime")
        .arg("--progress-template")
        .arg("download:MURMUR|%(progress._percent_str)s")
        .arg("--print-to-file")
        .arg("after_move:%(filepath)s")
        .arg(&info_file)
        .arg("-o")
        .arg(folder.join("%(title).150B [%(id)s].%(ext)s"))
        .arg("--no-playlist");

    if audio_only {
        command.arg("-f").arg("ba[ext=m4a]/ba/b");
    } else {
        command
            .arg("-f")
            .arg("bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/b")
            .arg("--merge-output-format")
            .arg("mp4");
    }

    let ffmpeg = crate::paths::ffmpeg();
    if let Some(parent) = ffmpeg
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        if ffmpeg.is_file() {
            command.arg("--ffmpeg-location").arg(parent);
        }
    }

    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut command);

    let mut child = crate::process::spawn(command)?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();

    if let Some(stdout) = stdout {
        let tx = tx.clone();
        thread::spawn(move || stream_lines(stdout, tx));
    }
    if let Some(stderr) = stderr {
        let tx = tx.clone();
        thread::spawn(move || stream_lines(stderr, tx));
    }
    drop(tx);

    let mut file: Option<PathBuf> = None;
    let mut errors: Vec<String> = Vec::new();

    for line in rx {
        if let Some(rest) = line.strip_prefix("MURMUR|") {
            if let Some(percent) = parse_percent(rest) {
                progress(percent, "Скачивание...");
            }
        } else if let Some(rest) = line.strip_prefix("MURMURFILE|") {
            file = Some(PathBuf::from(rest.trim()));
        } else if line.starts_with("ERROR:") {
            errors.push(line.trim().trim_start_matches("ERROR:").trim().to_string());
        }
    }

    let status = child.wait()?;
    if !status.success() {
        let _ = fs::remove_file(&info_file);
        bail!(
            "{}",
            errors
                .last()
                .cloned()
                .unwrap_or_else(|| format!("yt-dlp завершился с кодом {:?}", status.code()))
        );
    }

    if file.is_none() {
        file = read_printed_path(&info_file);
    }
    let _ = fs::remove_file(&info_file);

    if file.is_none() {
        file = newest_file(&folder, started);
    }

    let path = file.context("yt-dlp скачал файл, но не сообщил путь")?;
    if !path.is_file() {
        bail!("yt-dlp вернул несуществующий путь: {}", path.display());
    }
    progress(1.0, "Готово");
    Ok(path)
}

fn stream_lines<R: Read>(stream: R, tx: mpsc::Sender<String>) {
    let mut reader = BufReader::new(stream);
    let mut buffer = [0u8; 4096];
    let mut line = Vec::new();
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        for byte in &buffer[..read] {
            if *byte == b'\n' || *byte == b'\r' {
                if !line.is_empty() {
                    let text = String::from_utf8_lossy(&line).to_string();
                    let _ = tx.send(text);
                    line.clear();
                }
            } else {
                line.push(*byte);
            }
        }
    }
    if !line.is_empty() {
        let _ = tx.send(String::from_utf8_lossy(&line).to_string());
    }
}

fn read_printed_path(info_file: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(info_file).ok()?;
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(PathBuf::from)
}

fn newest_file(folder: &Path, started: SystemTime) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        if extension == "part" || extension == "ytdl" {
            continue;
        }
        let modified = entry.metadata().ok()?.modified().ok()?;
        if modified + std::time::Duration::from_secs(2) < started {
            continue;
        }
        if best
            .as_ref()
            .map(|(time, _)| modified > *time)
            .unwrap_or(true)
        {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

fn parse_percent(value: &str) -> Option<f32> {
    let number = value
        .trim()
        .trim_end_matches('%')
        .trim()
        .parse::<f32>()
        .ok()?;
    Some((number / 100.0).clamp(0.0, 1.0))
}

#[allow(dead_code)]
fn _path_exists(path: &Path) -> bool {
    path.is_file()
}
