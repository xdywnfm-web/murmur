use anyhow::{bail, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

struct Track {
    child: std::process::Child,
    path: PathBuf,
    pid: u32,
}

pub struct Recording {
    pub path: PathBuf,
    pub mic: Option<PathBuf>,
    pub system: Option<PathBuf>,
    pub duration: f64,
}

pub struct Recorder {
    tracks: Vec<Track>,
    loopback: Option<crate::loopback::Loopback>,
    started: Instant,
}

pub fn recordings_dir() -> PathBuf {
    crate::paths::data_dir().join("recordings")
}

pub fn list_input_devices() -> Result<Vec<String>> {
    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut command);
    let output = crate::process::output(command)?;
    let text = String::from_utf8_lossy(&output.stderr);

    let mut devices = Vec::new();
    for line in text.lines() {
        if !line.contains("(audio)") {
            continue;
        }
        let Some(start) = line.find('"') else {
            continue;
        };
        let Some(end) = line[start + 1..].find('"') else {
            continue;
        };
        let name = &line[start + 1..start + 1 + end];
        if !name.is_empty() && !devices.iter().any(|device| device == name) {
            devices.push(name.to_string());
        }
    }
    Ok(devices)
}

impl Recorder {
    pub fn start(device: &str, system: Option<&str>) -> Result<Self> {
        crate::paths::ensure_dirs()?;
        let directory = recordings_dir();
        std::fs::create_dir_all(&directory)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();

        let mut recorder = Self {
            tracks: Vec::new(),
            loopback: None,
            started: Instant::now(),
        };
        recorder
            .tracks
            .push(spawn_track(device, &directory, &format!("mic-{stamp}"))?);

        if let Some(system) = system.filter(|name| !name.trim().is_empty() && *name != device) {
            if system == "__loopback__" {
                match crate::loopback::Loopback::start() {
                    Ok(loopback) => recorder.loopback = Some(loopback),
                    Err(error) => {
                        recorder.stop_tracks();
                        bail!("Не удалось начать запись системного звука: {error}");
                    }
                }
            } else {
                match spawn_track(system, &directory, &format!("system-{stamp}")) {
                    Ok(track) => recorder.tracks.push(track),
                    Err(error) => {
                        recorder.stop_tracks();
                        bail!("Не удалось начать запись второго источника: {error}");
                    }
                }
            }
        }

        std::thread::sleep(Duration::from_millis(700));
        for track in &mut recorder.tracks {
            if let Ok(Some(status)) = track.child.try_wait() {
                recorder.stop_tracks();
                bail!(
                    "ffmpeg не смог начать запись (код {:?}). Устройство занято?",
                    status.code()
                );
            }
        }

        Ok(recorder)
    }

    pub fn stop(mut self) -> Result<Recording> {
        let duration = self.started.elapsed().as_secs_f64();
        let loopback_path = self
            .loopback
            .take()
            .and_then(|loopback| loopback.stop().ok());
        self.stop_tracks();

        let mut paths: Vec<PathBuf> = Vec::new();
        for track in &self.tracks {
            if track.path.is_file()
                && track.path.metadata().map(|meta| meta.len()).unwrap_or(0) > 1024
            {
                paths.push(track.path.clone());
            }
        }
        if let Some(path) = &loopback_path {
            if path.is_file() {
                paths.push(path.clone());
            }
        }
        if paths.is_empty() {
            bail!("Файлы записи не созданы");
        }

        let mic = self
            .tracks
            .iter()
            .find(|track| {
                track
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.starts_with("mic-"))
                    .unwrap_or(false)
            })
            .filter(|track| paths.contains(&track.path))
            .map(|track| track.path.clone());
        let system = loopback_path.clone().or_else(|| {
            self.tracks
                .iter()
                .find(|track| {
                    track
                        .path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name.starts_with("system-"))
                        .unwrap_or(false)
                })
                .filter(|track| paths.contains(&track.path))
                .map(|track| track.path.clone())
        });

        let path = if paths.len() > 1 {
            let mixed = recordings_dir().join(format!(
                "call-{}.wav",
                chrono::Local::now().format("%Y%m%d-%H%M%S")
            ));
            mix(&paths, &mixed)?;
            mixed
        } else {
            paths[0].clone()
        };

        Ok(Recording {
            path,
            mic,
            system,
            duration,
        })
    }

    fn stop_tracks(&mut self) {
        for track in &mut self.tracks {
            stop_track(track);
        }
    }
}

fn spawn_track(device: &str, directory: &Path, name: &str) -> Result<Track> {
    let path = directory.join(format!("{name}.wav"));
    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "dshow",
            "-i",
        ])
        .arg(format!("audio={device}"))
        .args(["-ac", "1", "-ar", "48000", "-c:a", "pcm_s16le"])
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut command);
    let child = crate::process::spawn(command)?;
    let pid = child.id();
    Ok(Track { child, path, pid })
}

fn stop_track(track: &mut Track) {
    if let Some(stdin) = track.child.stdin.as_mut() {
        let _ = stdin.write_all(b"q\n");
        let _ = stdin.flush();
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        match track.child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = track.child.kill();
                let _ = track.child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => break,
        }
    }
    crate::process::unregister(track.pid);
}

fn mix(paths: &[PathBuf], output: &Path) -> Result<()> {
    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command.args(["-y", "-hide_banner", "-loglevel", "error"]);
    for path in paths {
        command.arg("-i").arg(path);
    }
    let inputs: String = (0..paths.len())
        .map(|index| format!("[{index}:a]"))
        .collect();
    command
        .arg("-filter_complex")
        .arg(format!(
            "{inputs}amix=inputs={}:duration=longest:normalize=0[out]",
            paths.len()
        ))
        .arg("-map")
        .arg("[out]")
        .arg("-ac")
        .arg("1")
        .arg("-ar")
        .arg("48000")
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut command);
    let result = crate::process::output(command)?;
    if !result.status.success() {
        bail!(
            "Не удалось смешать дорожки: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
    }
    Ok(())
}

pub fn check_device(device: &str) -> Result<()> {
    if list_input_devices()?.iter().any(|name| name == device) {
        Ok(())
    } else {
        bail!("Устройство не найдено: {device}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_two_tracks() {
        let dir = crate::paths::temp_dir().join("recorder-test");
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("a.wav");
        let second = dir.join("b.wav");
        for (path, frequency) in [(&first, "440"), (&second, "660")] {
            let status = std::process::Command::new(crate::paths::ffmpeg())
                .args([
                    "-y",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                ])
                .arg(format!("sine=frequency={frequency}:duration=1"))
                .arg(path)
                .status()
                .unwrap();
            assert!(status.success());
        }
        let output = dir.join("mixed.wav");
        mix(&[first, second], &output).unwrap();
        assert!(output.is_file());
        assert!(output.metadata().unwrap().len() > 10_000);
    }
}
