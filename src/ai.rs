use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

use crate::transcript::{Analysis, Transcript};

pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";
pub const DEFAULT_MODEL: &str = "qwen3:8b";

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
}

#[derive(Deserialize)]
struct ChatReply {
    message: Option<ChatMessage>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct ChatMessage {
    content: String,
}

pub fn models(base_url: &str) -> Result<Vec<String>> {
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
    let response = ureq::get(&url)
        .timeout(Duration::from_secs(4))
        .call()
        .context("Ollama не запущен")?;
    let text = response.into_string()?;
    let tags: Tags = serde_json::from_str(&text).context("Ollama вернул невалидный ответ")?;
    Ok(tags.models.into_iter().map(|model| model.name).collect())
}

pub(crate) fn complete(
    base_url: &str,
    model: &str,
    system: &str,
    user: &str,
    schema: Option<Value>,
    temperature: f64,
) -> Result<String> {
    let mut body = json!({
        "model": model,
        "stream": false,
        "think": false,
        "keep_alive": "10m",
        "options": { "num_ctx": 8192, "temperature": temperature },
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    });
    if let Some(schema) = schema {
        body["format"] = schema;
    }

    let url = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let response = ureq::post(&url)
        .timeout(Duration::from_secs(900))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .context("Ollama не ответил")?;
    let text = response.into_string()?;
    let reply: ChatReply = serde_json::from_str(&text).context("Ollama вернул невалидный ответ")?;
    if let Some(error) = reply.error {
        bail!(error);
    }
    let content = reply
        .message
        .map(|message| message.content)
        .unwrap_or_default();
    Ok(strip_thinking(&content))
}

pub fn analyze(transcript: &Transcript, base_url: &str, model: &str) -> Result<Analysis> {
    let context = transcript_context(transcript, 14_000);
    let system = "Ты — редактор расшифровок. Отвечай только валидным JSON без markdown. \
        Таймкоды указывай в секундах. Не выдумывай факты, которых нет в тексте.";
    let user = format!(
        "Расшифровка:\n{context}\n\n\
         Сделай: краткое резюме, главные мысли, задачи/договорённости, главы и 5 самых цепляющих моментов для Shorts. \
         Верни JSON с полями summary, key_points, action_items, chapters, highlights. \
         chapters: start и title. highlights: start, end, title, hook, score от 1 до 10."
    );
    let schema = json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string" },
            "key_points": { "type": "array", "items": { "type": "string" } },
            "action_items": { "type": "array", "items": { "type": "string" } },
            "chapters": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "start": { "type": "number" },
                        "title": { "type": "string" }
                    },
                    "required": ["start", "title"]
                }
            },
            "highlights": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "start": { "type": "number" },
                        "end": { "type": "number" },
                        "title": { "type": "string" },
                        "hook": { "type": "string" },
                        "score": { "type": "integer" }
                    },
                    "required": ["start", "end", "title", "hook", "score"]
                }
            }
        },
        "required": ["summary", "key_points", "action_items", "chapters", "highlights"]
    });

    let raw = complete(base_url, model, system, &user, Some(schema), 0.2)?;
    let json_text = extract_json(&raw);
    let mut analysis: Analysis =
        serde_json::from_str(json_text).context("ИИ вернул невалидный JSON")?;
    sanitize(&mut analysis, transcript.duration);
    Ok(analysis)
}

fn sanitize(analysis: &mut Analysis, duration: Option<f64>) {
    analysis.chapters.retain(|chapter| chapter.start >= 0.0);
    analysis.chapters.sort_by(|left, right| {
        left.start
            .partial_cmp(&right.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    analysis.highlights.retain(|highlight| {
        highlight.start >= 0.0
            && highlight.end > highlight.start
            && highlight.end - highlight.start <= 180.0
    });
    for highlight in &mut analysis.highlights {
        if let Some(duration) = duration {
            highlight.start = highlight.start.min((duration - 1.0).max(0.0));
            highlight.end = highlight.end.min(duration);
            if highlight.end <= highlight.start {
                highlight.end = (highlight.start + 15.0).min(duration);
            }
        }
        highlight.score = highlight.score.clamp(1, 10);
    }
    analysis
        .highlights
        .sort_by(|left, right| right.score.cmp(&left.score));
}

pub fn chat(
    transcript: &Transcript,
    question: &str,
    base_url: &str,
    model: &str,
) -> Result<String> {
    let context = transcript_context(transcript, 14_000);
    let system = "Отвечай по-русски, кратко и по делу. Опирайся только на расшифровку. \
        Если ответа в тексте нет, прямо скажи об этом.";
    let user = format!("Расшифровка:\n{context}\n\nВопрос: {question}");
    complete(base_url, model, system, &user, None, 0.3)
}

fn transcript_context(transcript: &Transcript, limit: usize) -> String {
    let mut out = String::new();
    for segment in &transcript.segments {
        let line = format!(
            "[{}] {}\n",
            crate::export::stamp(segment.start, "."),
            segment.text
        );
        if out.len() + line.len() > limit {
            break;
        }
        out.push_str(&line);
    }
    out
}

pub(crate) fn extract_json(text: &str) -> &str {
    let start = text.find('{');
    let end = text.rfind('}');
    match (start, end) {
        (Some(start), Some(end)) if end > start => &text[start..=end],
        _ => text,
    }
}

fn strip_thinking(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(start) = out.find("<think") {
        if let Some(close) = out[start..].find("</think") {
            let end = start + close + "</think".len();
            let end = if out[end..].starts_with('>') {
                end + 1
            } else {
                end
            };
            out.replace_range(start..end, "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Chapter, Highlight};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(body: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = Vec::new();
                let mut chunk = [0u8; 1024];
                let header_end = loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break 0;
                    }
                    request.extend_from_slice(&chunk[..read]);
                    if let Some(position) =
                        request.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        break position + 4;
                    }
                };
                let length = std::str::from_utf8(&request[..header_end])
                    .ok()
                    .and_then(|headers| {
                        headers.lines().find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                    })
                    .unwrap_or(0);
                while request.len() < header_end + length {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&chunk[..read]);
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    #[test]
    fn parses_ollama_models() {
        let url = serve_once(r#"{"models":[{"name":"qwen3:8b"},{"name":"llama3.2"}]}"#.to_string());
        let names = models(&url).unwrap();
        assert_eq!(names, vec!["qwen3:8b", "llama3.2"]);
    }

    #[test]
    fn parses_analysis_json() {
        let url = serve_once(
            serde_json::json!({
                "message": {
                    "content": "{\"summary\":\"Коротко\",\"key_points\":[\"Пункт\"],\"action_items\":[],\"chapters\":[],\"highlights\":[]}"
                }
            })
            .to_string(),
        );
        let transcript = Transcript {
            id: "test".into(),
            title: "Тест".into(),
            source_path: String::new(),
            model: String::new(),
            language: None,
            duration: Some(60.0),
            created_at: String::new(),
            segments: vec![crate::transcript::Segment {
                start: 0.0,
                end: 1.0,
                text: "Привет".into(),
                speaker: None,
                words: None,
            }],
            analysis: None,
            playback_path: None,
            chess_review: None,
        };
        let analysis = analyze(&transcript, &url, "qwen3:8b").unwrap();
        assert_eq!(analysis.summary, "Коротко");
        assert_eq!(analysis.key_points, vec!["Пункт"]);
    }

    #[test]
    fn clamps_hallucinated_highlights() {
        let mut analysis = Analysis {
            summary: String::new(),
            key_points: vec![],
            action_items: vec![],
            chapters: vec![
                Chapter {
                    start: 20.0,
                    title: "b".into(),
                },
                Chapter {
                    start: 5.0,
                    title: "a".into(),
                },
            ],
            highlights: vec![Highlight {
                start: 100.0,
                end: 200.0,
                title: "long".into(),
                hook: String::new(),
                score: 12,
            }],
        };
        sanitize(&mut analysis, Some(60.0));
        assert_eq!(analysis.chapters[0].title, "a");
        assert_eq!(analysis.highlights[0].score, 10);
        assert!(analysis.highlights[0].start <= 59.0);
        assert!(analysis.highlights[0].end <= 60.0);
    }
}
