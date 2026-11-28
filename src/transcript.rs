use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Analysis {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub key_points: Vec<String>,
    #[serde(default)]
    pub action_items: Vec<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub highlights: Vec<Highlight>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Chapter {
    pub start: f64,
    pub title: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Highlight {
    pub start: f64,
    pub end: f64,
    pub title: String,
    pub hook: String,
    pub score: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Transcript {
    #[serde(default)]
    pub id: String,
    pub title: String,
    pub source_path: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    pub created_at: String,
    pub segments: Vec<Segment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Analysis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chess_review: Option<crate::chess::ChessReview>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<Word>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

impl Transcript {
    pub fn plain_text(&self) -> String {
        self.segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Joins the mic and system tracks into one timeline: speaker 0 is you, speaker 1 is the call.
pub fn merge_speakers(mic: Vec<Segment>, system: Vec<Segment>) -> Vec<Segment> {
    let mut segments = Vec::with_capacity(mic.len() + system.len());
    for mut segment in mic {
        segment.speaker = Some(0);
        segments.push(segment);
    }
    for mut segment in system {
        segment.speaker = Some(1);
        segments.push(segment);
    }
    segments.sort_by(|left, right| {
        left.start
            .partial_cmp(&right.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start: f64, text: &str) -> Segment {
        Segment {
            start,
            end: start + 1.0,
            text: text.to_string(),
            speaker: None,
            words: None,
        }
    }

    #[test]
    fn merges_two_tracks_in_time_order() {
        let merged = merge_speakers(
            vec![segment(3.0, "поздно"), segment(0.5, "я")],
            vec![segment(2.0, "собеседник")],
        );
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].text, "я");
        assert_eq!(merged[1].speaker, Some(1));
        assert_eq!(merged[2].text, "поздно");
    }
}
