use crate::transcript::Transcript;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Txt,
    TxtTimed,
    Srt,
    Vtt,
    Markdown,
    Json,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 6] = [
        ExportFormat::Srt,
        ExportFormat::Txt,
        ExportFormat::TxtTimed,
        ExportFormat::Vtt,
        ExportFormat::Markdown,
        ExportFormat::Json,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::TxtTimed => "txt-timed",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Markdown => "md",
            Self::Json => "json",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Txt => "Текст (.txt)",
            Self::TxtTimed => "Текст с таймкодами (.txt)",
            Self::Srt => "Субтитры SRT (.srt)",
            Self::Vtt => "Субтитры WebVTT (.vtt)",
            Self::Markdown => "Markdown с таймкодами (.md)",
            Self::Json => "JSON (.json)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Txt | Self::TxtTimed => "txt",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Markdown => "md",
            Self::Json => "json",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "txt" => Some(Self::Txt),
            "txt-timed" | "timed" => Some(Self::TxtTimed),
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "md" | "markdown" => Some(Self::Markdown),
            "json" => Some(Self::Json),
            _ => None,
        }
    }
}

pub fn render(transcript: &Transcript, format: ExportFormat) -> String {
    match format {
        ExportFormat::Txt => transcript
            .segments
            .iter()
            .map(line_text)
            .collect::<Vec<_>>()
            .join("\n"),
        ExportFormat::TxtTimed => transcript
            .segments
            .iter()
            .map(|segment| format!("[{}] {}", stamp(segment.start, "."), line_text(segment)))
            .collect::<Vec<_>>()
            .join("\n"),
        ExportFormat::Srt => transcript
            .segments
            .iter()
            .enumerate()
            .map(|(index, segment)| {
                format!(
                    "{}\n{} --> {}\n{}\n",
                    index + 1,
                    stamp(segment.start, ","),
                    stamp(segment.end, ","),
                    line_text(segment)
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        ExportFormat::Vtt => {
            let mut out = String::from("WEBVTT\n\n");
            for segment in &transcript.segments {
                out.push_str(&format!(
                    "{} --> {}\n{}\n\n",
                    stamp(segment.start, "."),
                    stamp(segment.end, "."),
                    line_text(segment)
                ));
            }
            out
        }
        ExportFormat::Markdown => {
            let mut out = format!("# {}\n\n", transcript.title);
            if let Some(language) = &transcript.language {
                out.push_str(&format!("Язык: `{language}`\n\n"));
            }
            for segment in &transcript.segments {
                out.push_str(&format!(
                    "**[{}]** {}\n\n",
                    stamp(segment.start, "."),
                    line_text(segment)
                ));
            }
            out
        }
        ExportFormat::Json => {
            serde_json::to_string_pretty(transcript).unwrap_or_else(|_| "{}".to_string())
        }
    }
}

fn line_text(segment: &crate::transcript::Segment) -> String {
    match segment.speaker {
        Some(speaker) => format!("Спикер {}: {}", speaker + 1, segment.text),
        None => segment.text.clone(),
    }
}

pub fn stamp(seconds: f64, separator: &str) -> String {
    let total_ms = (seconds.max(0.0) * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let minutes = (total_ms / 60_000) % 60;
    let secs = (total_ms / 1000) % 60;
    let millis = total_ms % 1000;
    format!("{hours:02}:{minutes:02}:{secs:02}{separator}{millis:03}")
}
