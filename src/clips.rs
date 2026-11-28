use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::transcript::Transcript;

pub fn clips_dir() -> PathBuf {
    dirs::video_dir()
        .or_else(dirs::download_dir)
        .unwrap_or_else(crate::paths::data_dir)
        .join("Murmur")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionStyle {
    Karaoke,
    Bold,
    Neon,
    Minimal,
}

impl CaptionStyle {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "karaoke" => Some(Self::Karaoke),
            "bold" => Some(Self::Bold),
            "neon" => Some(Self::Neon),
            "minimal" => Some(Self::Minimal),
            _ => None,
        }
    }

    fn ass(self) -> &'static str {
        match self {
            Self::Karaoke => {
                "Style: Murmur,Inter,74,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,7,2,2,70,70,240,1"
            }
            Self::Bold => {
                "Style: Murmur,Inter,84,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,10,3,2,60,60,240,1"
            }
            Self::Neon => {
                "Style: Murmur,Inter,78,&H00F5FFFF,&H00F5FFFF,&H00FF9A26,&H80000000,-1,0,0,0,100,100,2,0,1,5,6,2,70,70,240,1"
            }
            Self::Minimal => {
                "Style: Murmur,Inter,64,&H00FFFFFF,&H00FFFFFF,&H00000000,&H99000000,-1,0,0,0,100,100,0,0,3,24,0,2,70,70,240,1"
            }
        }
    }
}

pub(crate) fn render_video_with_ass(
    source: &Path,
    start: f64,
    length: f64,
    smart_crop: bool,
    work_dir: &Path,
    ass_name: &str,
    output: &Path,
    mut progress: impl FnMut(f32, &str),
) -> Result<()> {
    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostats")
        .arg("-progress")
        .arg("pipe:1")
        .arg("-ss")
        .arg(format!("{start:.3}"))
        .arg("-t")
        .arg(format!("{length:.3}"))
        .arg("-i")
        .arg(source)
        .current_dir(work_dir);

    let subtitle_filter = if ass_name.is_empty() {
        String::new()
    } else {
        format!(",subtitles={ass_name}")
    };

    let mut face_path = None;
    if smart_crop {
        progress(0.04, "Поиск лиц...");
        if let Ok(path) = crate::face::detect(source, start, length) {
            if path.scaled_width >= 1080.0 {
                face_path = Some(path);
            }
        }
    }
    let filter = if let Some(path) = face_path {
        let samples = path.crop_samples(length);
        let expression = crate::face::crop_expression(&samples);
        format!(
            "[0:v]scale=-2:1920,setsar=1,crop=1080:1920:x='{expression}':y=0{subtitle_filter},format=yuv420p[v]"
        )
    } else {
        format!(
            "[0:v]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,setsar=1,boxblur=20:5[bg];\
             [0:v]scale=1080:1920:force_original_aspect_ratio=decrease[fg];\
             [bg][fg]overlay=(W-w)/2:(H-h)/2{subtitle_filter},format=yuv420p[v]"
        )
    };
    command.args(["-filter_complex", &filter, "-map", "[v]", "-map", "0:a?"]);
    run_render(command, output, length, "Рендер...", progress)
}

fn run_render(
    mut command: std::process::Command,
    output: &Path,
    length: f64,
    status: &str,
    mut progress: impl FnMut(f32, &str),
) -> Result<()> {
    command
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20"])
        .args(["-c:a", "aac", "-b:a", "192k"])
        .args(["-movflags", "+faststart", "-shortest"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut command);

    let mut child = crate::process::spawn(command)?;
    let stderr = child.stderr.take();
    let errors = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    if let Some(stderr) = stderr {
        let errors = errors.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut errors = errors.lock().unwrap_or_else(|poison| poison.into_inner());
                errors.push(line);
                if errors.len() > 40 {
                    errors.remove(0);
                }
            }
        });
    }
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(value) = line.strip_prefix("out_time_ms=") {
                if let Ok(micros) = value.trim().parse::<f64>() {
                    let seconds = micros / 1_000_000.0;
                    progress(
                        (0.05 + 0.93 * (seconds / length.max(0.1)).clamp(0.0, 1.0) as f32)
                            .min(0.98),
                        status,
                    );
                }
            }
        }
    }
    let status = child.wait()?;
    if !status.success() {
        let errors = errors.lock().unwrap_or_else(|poison| poison.into_inner());
        let message = errors
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("ffmpeg завершился с кодом {:?}", status.code()));
        bail!("{message}");
    }
    if !output.is_file() {
        bail!("Видео не создано");
    }
    Ok(())
}

pub fn render(
    transcript: &Transcript,
    start: f64,
    end: f64,
    title: &str,
    smart_crop: bool,
    style: CaptionStyle,
    mut progress: impl FnMut(f32, &str),
) -> Result<PathBuf> {
    let source = Path::new(&transcript.source_path);
    if !source.is_file() {
        bail!("Исходный файл не найден: {}", source.display());
    }
    let start = start.max(0.0);
    let end = end.max(start + 1.0);
    if let Some(duration) = transcript.duration {
        if start >= duration {
            bail!("Начало клипа за пределами записи");
        }
    }
    let length = end - start;

    crate::paths::ensure_dirs()?;
    let directory = clips_dir();
    std::fs::create_dir_all(&directory)?;
    let safe = sanitize(title);
    let output = directory.join(format!(
        "{}-{}.mp4",
        if safe.is_empty() { "clip" } else { &safe },
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));

    let work = crate::paths::temp_dir().join("clips");
    std::fs::create_dir_all(&work)?;
    let subtitles = work.join("clip.ass");
    let has_captions = write_captions(&subtitles, transcript, start, end, title, style)?;

    progress(0.02, "Подготовка клипа...");
    let has_video = crate::audio::probe_has_video(source).unwrap_or(false);

    if has_video {
        let ass_name = if has_captions { "clip.ass" } else { "" };
        render_video_with_ass(
            source,
            start,
            length,
            smart_crop,
            &work,
            ass_name,
            &output,
            &mut progress,
        )?;
        progress(1.0, "Клип готов");
        return Ok(output);
    }

    let subtitle_filter = if has_captions {
        ",subtitles=clip.ass"
    } else {
        ""
    };
    let mut command = std::process::Command::new(crate::paths::ffmpeg());
    command
        .arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostats")
        .arg("-progress")
        .arg("pipe:1")
        .current_dir(&work)
        .arg("-f")
        .arg("lavfi")
        .arg("-i")
        .arg("color=c=0x120f2b:s=1080x1920:r=30")
        .arg("-ss")
        .arg(format!("{start:.3}"))
        .arg("-t")
        .arg(format!("{length:.3}"))
        .arg("-i")
        .arg(source);
    let filter = format!(
        "[1:a]showwaves=s=960x400:mode=cline:rate=30:colors=0x8C6BFF,format=yuva420p[wave];\
         [0:v][wave]overlay=(W-w)/2:(H-h)/2{subtitle_filter},format=yuv420p[v]"
    );
    command.args(["-filter_complex", &filter, "-map", "[v]", "-map", "1:a"]);

    command
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20"])
        .args(["-c:a", "aac", "-b:a", "192k"])
        .args(["-movflags", "+faststart", "-shortest"])
        .arg(&output)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut command);

    let mut child = crate::process::spawn(command)?;
    let stderr = child.stderr.take();
    let errors = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    if let Some(stderr) = stderr {
        let errors = errors.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut errors = errors.lock().unwrap_or_else(|poison| poison.into_inner());
                errors.push(line);
                if errors.len() > 40 {
                    errors.remove(0);
                }
            }
        });
    }

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(value) = line.strip_prefix("out_time_ms=") {
                if let Ok(micros) = value.trim().parse::<f64>() {
                    let seconds = micros / 1_000_000.0;
                    progress(
                        (0.05 + 0.93 * (seconds / length).clamp(0.0, 1.0) as f32).min(0.98),
                        "Рендер клипа...",
                    );
                }
            }
        }
    }

    let status = child.wait()?;
    if !status.success() {
        let errors = errors.lock().unwrap_or_else(|poison| poison.into_inner());
        let message = errors
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("ffmpeg завершился с кодом {:?}", status.code()));
        bail!("{message}");
    }
    if !output.is_file() {
        bail!("Клип не создан");
    }
    progress(1.0, "Клип готов");
    Ok(output)
}

fn write_captions(
    path: &Path,
    transcript: &Transcript,
    start: f64,
    end: f64,
    title: &str,
    style: CaptionStyle,
) -> Result<bool> {
    let mut lines = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 1080\nPlayResY: 1920\nWrapStyle: 0\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         {}\n\
         Style: Title,Inter,52,&H00FFFFFF,&H00FFFFFF,&H00000000,&H66000000,-1,0,0,0,100,100,0,0,3,16,0,8,90,90,150,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        style.ass()
    );
    let title = escape(title);
    if !title.is_empty() {
        lines.push_str(&format!(
            "Dialogue: 1,0:00:00.00,0:00:03.00,Title,,0,0,0,,{}\n",
            title
        ));
    }
    let mut count = 0;
    for segment in &transcript.segments {
        let from = segment.start.max(start);
        let to = segment.end.min(end);
        if to - from < 0.15 {
            continue;
        }

        if let Some(words) = &segment.words {
            let mut group: Vec<&crate::transcript::Word> = Vec::new();
            for word in words {
                if word.end <= start || word.start >= end || word.text.trim().is_empty() {
                    continue;
                }
                if let Some(last) = group.last() {
                    let chars: usize = group
                        .iter()
                        .map(|item| item.text.chars().count() + 1)
                        .sum::<usize>()
                        + word.text.chars().count();
                    let pause = word.start - last.end > 0.6;
                    let punct = last
                        .text
                        .chars()
                        .last()
                        .map(|ch| ".!?,:;…".contains(ch))
                        .unwrap_or(false);
                    if group.len() >= 3 || chars > 18 || pause || punct {
                        count += push_caption(&mut lines, &group, start, end);
                        group.clear();
                    }
                }
                group.push(word);
            }
            count += push_caption(&mut lines, &group, start, end);
            continue;
        }

        let text = escape(&segment.text);
        if text.is_empty() {
            continue;
        }
        lines.push_str(&format!(
            "Dialogue: 0,{},{},Murmur,,0,0,0,,{}\n",
            stamp(from - start),
            stamp((to - start).max(from - start + 0.3)),
            text
        ));
        count += 1;
    }
    if count == 0 && title.is_empty() {
        return Ok(false);
    }
    std::fs::write(path, lines).context("Не удалось записать субтитры")?;
    Ok(true)
}

fn push_caption(
    lines: &mut String,
    group: &[&crate::transcript::Word],
    start: f64,
    end: f64,
) -> usize {
    let Some(first) = group.first() else {
        return 0;
    };
    let Some(last) = group.last() else {
        return 0;
    };
    let from = (first.start - start).max(0.0);
    let to = ((last.end - start) + 0.2).min(end - start).max(from + 0.25);
    let text = group
        .iter()
        .map(|word| word.text.trim())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let text = escape(&text);
    if text.is_empty() {
        return 0;
    }
    lines.push_str(&format!(
        "Dialogue: 0,{},{},Murmur,,0,0,0,,{}\n",
        stamp(from),
        stamp(to),
        text
    ));
    1
}

pub(crate) fn stamp(seconds: f64) -> String {
    let total = seconds.max(0.0);
    let hours = (total / 3600.0) as u32;
    let minutes = ((total % 3600.0) / 60.0) as u32;
    let secs = total % 60.0;
    format!("{hours}:{minutes:02}:{secs:05.2}")
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('{', "(")
        .replace('}', ")")
        .replace('\n', "\\N")
        .trim()
        .to_string()
}

pub(crate) fn sanitize(title: &str) -> String {
    title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' || ch == ' ' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(60)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_captions_into_short_groups() {
        let words = vec![
            crate::transcript::Word {
                text: "один".into(),
                start: 0.0,
                end: 0.4,
            },
            crate::transcript::Word {
                text: "два".into(),
                start: 0.4,
                end: 0.8,
            },
            crate::transcript::Word {
                text: "три".into(),
                start: 0.8,
                end: 1.2,
            },
            crate::transcript::Word {
                text: "четыре".into(),
                start: 1.2,
                end: 1.6,
            },
        ];
        let refs: Vec<&crate::transcript::Word> = words.iter().take(3).collect();
        let mut lines = String::new();
        assert_eq!(push_caption(&mut lines, &refs, 0.0, 5.0), 1);
        assert!(lines.contains("один два три"));
        assert!(lines.contains("0:00:00.00,0:00:01.40"));
    }
}
