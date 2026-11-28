use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::fs;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::transcript::{Segment, Word};

pub struct Options {
    pub model_path: PathBuf,
    pub language: String,
    pub translate: bool,
    pub high_accuracy: bool,
    pub threads: u32,
    pub prompt: String,
}

#[derive(Deserialize)]
struct WhisperJson {
    #[serde(default)]
    transcription: Vec<WhisperSegment>,
    result: Option<WhisperResult>,
}

#[derive(Deserialize)]
struct WhisperSegment {
    offsets: Offsets,
    text: String,
    #[serde(default)]
    tokens: Vec<WhisperToken>,
}

#[derive(Deserialize)]
struct WhisperToken {
    text: String,
    offsets: Offsets,
}

#[derive(Deserialize)]
struct Offsets {
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
struct WhisperResult {
    language: Option<String>,
}

pub struct RawResult {
    pub segments: Vec<Segment>,
    pub language: Option<String>,
}

pub fn transcribe(
    input_wav: &Path,
    options: &Options,
    mut progress: impl FnMut(f32, &str),
) -> Result<RawResult> {
    crate::paths::ensure_dirs()?;
    let output_prefix = crate::paths::temp_dir().join("whisper-out");
    let json_path = output_prefix.with_extension("json");
    let _ = fs::remove_file(&json_path);

    let cli = crate::paths::whisper_cli()
        .context("whisper-cli.exe не найден. Установите: murmur tools install-whisper")?;

    let mut cmd = std::process::Command::new(cli);
    cmd.arg("-m")
        .arg(&options.model_path)
        .arg("-f")
        .arg(input_wav)
        .arg("-l")
        .arg(if options.language.trim().is_empty() {
            "auto"
        } else {
            options.language.as_str()
        })
        .arg("-t")
        .arg(options.threads.max(1).to_string())
        .arg("-ojf")
        .arg("-pp")
        .arg("-of")
        .arg(&output_prefix);

    if options.translate {
        cmd.arg("-tr");
    }
    if options.high_accuracy {
        cmd.arg("-bs").arg("5");
    }
    if !options.prompt.trim().is_empty() {
        cmd.arg("--prompt").arg(options.prompt.trim());
        cmd.arg("--carry-initial-prompt");
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::paths::hide_console(&mut cmd);

    let mut child = crate::process::spawn(cmd).context("Не удалось запустить whisper-cli")?;
    let pid = child.id();

    if let Some(stderr) = child.stderr.take() {
        let mut reader = BufReader::new(stderr);
        let mut bytes = [0u8; 4096];
        let mut line = String::new();
        let mut last = -1.0f32;
        loop {
            let read = match reader.read(&mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            for byte in &bytes[..read] {
                if *byte == b'\n' || *byte == b'\r' {
                    if !line.is_empty() {
                        if let Some(value) = parse_progress(&line) {
                            if (value - last).abs() > 0.0001 {
                                last = value;
                                progress(value, "Расшифровка...");
                            }
                        }
                        line.clear();
                    }
                } else if byte.is_ascii() {
                    line.push(*byte as char);
                }
            }
        }
        if let Some(value) = parse_progress(&line) {
            if (value - last).abs() > 0.0001 {
                progress(value, "Расшифровка...");
            }
        }
    }

    let status = child.wait();
    crate::process::unregister(pid);
    let status = status?;
    if !status.success() {
        bail!("whisper-cli завершился с ошибкой (код {:?})", status.code());
    }

    let json = fs::read_to_string(&json_path)
        .with_context(|| format!("Не найден JSON whisper.cpp: {}", json_path.display()))?;
    let parsed: WhisperJson =
        serde_json::from_str(&json).context("Не удалось разобрать JSON whisper.cpp")?;

    let segments = parsed
        .transcription
        .into_iter()
        .filter_map(|segment| {
            let text = segment.text.trim().to_string();
            if text.is_empty() {
                None
            } else {
                let words = words_from_tokens(&segment.tokens);
                Some(Segment {
                    start: segment.offsets.from as f64 / 1000.0,
                    end: segment.offsets.to as f64 / 1000.0,
                    text,
                    speaker: None,
                    words: if words.is_empty() { None } else { Some(words) },
                })
            }
        })
        .collect();

    Ok(RawResult {
        segments,
        language: parsed.result.and_then(|result| result.language),
    })
}

fn words_from_tokens(tokens: &[WhisperToken]) -> Vec<Word> {
    let mut words = Vec::new();
    let mut text = String::new();
    let mut start = 0i64;
    let mut end = 0i64;

    for token in tokens {
        if token.text.starts_with("[_") {
            continue;
        }
        let piece = token.text.as_str();
        if piece.trim().is_empty() {
            continue;
        }
        let starts_word = piece.starts_with(' ') && !text.is_empty();
        if starts_word {
            words.push(Word {
                text: text.trim().to_string(),
                start: start as f64 / 1000.0,
                end: end as f64 / 1000.0,
            });
            text.clear();
            start = token.offsets.from;
        } else if text.is_empty() {
            start = token.offsets.from;
        }
        text.push_str(piece);
        end = token.offsets.to.max(token.offsets.from);
    }

    if !text.trim().is_empty() {
        words.push(Word {
            text: text.trim().to_string(),
            start: start as f64 / 1000.0,
            end: end as f64 / 1000.0,
        });
    }
    words
}

fn parse_progress(line: &str) -> Option<f32> {
    let index = line.find("progress =")?;
    let rest = line[index + "progress =".len()..].trim_start();
    let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    let value: f32 = digits.parse().ok()?;
    Some((value / 100.0).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, from: i64, to: i64) -> WhisperToken {
        WhisperToken {
            text: text.to_string(),
            offsets: Offsets { from, to },
        }
    }

    #[test]
    fn merges_tokens_into_words() {
        let tokens = vec![
            token("[_BEG_]", 0, 0),
            token(" при", 100, 300),
            token("вет", 300, 500),
            token(",", 500, 520),
            token(" как", 600, 800),
            token(" дела", 800, 1000),
            token(".", 1000, 1010),
        ];
        let words = words_from_tokens(&tokens);
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].text, "привет,");
        assert_eq!(words[1].start, 0.6);
        assert_eq!(words[2].text, "дела.");
    }
}
