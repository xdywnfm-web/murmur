use anyhow::{bail, Context, Result};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::chess::{ChessMove, ChessReview};
use crate::transcript::Transcript;

pub fn render(
    transcript: &Transcript,
    title: &str,
    smart_crop: bool,
    mut progress: impl FnMut(f32, &str),
) -> Result<PathBuf> {
    let review = transcript
        .chess_review
        .as_ref()
        .context("Сначала сгенерируйте разбор")?;
    let source = Path::new(&transcript.source_path);
    if !source.is_file() {
        bail!("Исходный файл не найден: {}", source.display());
    }
    if !crate::audio::probe_has_video(source).unwrap_or(false) {
        bail!("Для шахматного разбора нужен видеофайл");
    }
    let duration = review.end - review.start;
    if duration <= 0.5 {
        bail!("Слишком короткий диапазон для клипа");
    }
    let work = crate::paths::temp_dir().join("chess");
    std::fs::create_dir_all(&work)?;
    std::fs::create_dir_all(crate::clips::clips_dir())?;
    let ass = work.join("review.ass");
    std::fs::write(&ass, build_ass(review)?)?;
    let safe = crate::clips::sanitize(title);
    let output = crate::clips::clips_dir().join(format!(
        "{}-chess-{}.mp4",
        if safe.is_empty() { "review" } else { &safe },
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    progress(0.02, "Подготовка шахматного клипа...");
    crate::clips::render_video_with_ass(
        source,
        review.start,
        duration,
        smart_crop,
        &work,
        "review.ass",
        &output,
        &mut progress,
    )?;
    progress(1.0, "Шахматный клип готов");
    Ok(output)
}

pub(crate) fn build_ass(review: &ChessReview) -> Result<String> {
    let duration = (review.end - review.start).max(0.5);
    let mut out = String::from(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 1080\nPlayResY: 1920\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Names,Inter,34,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,3,12,0,7,20,20,0,1\n\
         Style: Percent,Inter,30,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,3,10,0,7,20,20,0,1\n\
         Style: Log,Inter,30,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,3,12,0,7,20,20,0,1\n\
         Style: Comment,Inter,42,&H00FFFFFF,&H00FFFFFF,&H00000000,&H99000000,-1,0,0,0,100,100,0,0,3,18,0,5,20,20,0,1\n\
         Style: Badge,Inter,54,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,-1,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1\n\
         Style: BadgeLabel,Inter,26,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,3,8,0,5,0,0,0,1\n\
         Style: Bar,Inter,20,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,-1,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1\n\
         Style: Result,Inter,46,&H00FFFFFF,&H00FFFFFF,&H00000000,&H99000000,-1,0,0,0,100,100,0,0,3,18,0,5,20,20,0,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );

    let white = crate::clips::escape(&review.white_name);
    let black = crate::clips::escape(&review.black_name);
    write_event(
        &mut out,
        0,
        0.0,
        duration,
        "Names",
        &format!("{{\\an7\\pos(60,54)}}{white}"),
    );
    write_event(
        &mut out,
        0,
        0.0,
        duration,
        "Names",
        &format!("{{\\an9\\pos(1020,54)}}{black}"),
    );
    let first_anim = review
        .moves
        .first()
        .map(|mov| {
            let start = (mov.start - review.start).clamp(0.0, duration);
            let end = (mov.end - review.start).clamp(start, duration);
            (start + 0.25).max(end - 0.15).min(duration) + 0.4
        })
        .map(|value| value.min(duration))
        .unwrap_or(duration);
    write_event(
        &mut out,
        5,
        0.0,
        first_anim,
        "Percent",
        "{\\an7\\pos(60,96)\\fs30}50%",
    );
    write_event(
        &mut out,
        5,
        0.0,
        first_anim,
        "Percent",
        "{\\an9\\pos(1020,96)\\fs30}50%",
    );

    write_event(
        &mut out,
        0,
        0.0,
        duration,
        "Bar",
        "{\\pos(0,0)\\p1\\c&H2B2B2B&}m 60 130 l 1020 130 1020 166 60 166",
    );

    let mut previous = 50.0f64;
    let mut cursor = 0.0f64;
    for (index, mov) in review.moves.iter().enumerate() {
        let start = (mov.start - review.start).clamp(0.0, duration);
        let end = (mov.end - review.start).clamp(start, duration);
        if start > cursor {
            write_bar(&mut out, cursor, start, previous);
        }
        let anim_start = (start + 0.25).max(end - 0.15).min(duration);
        let anim_end = (anim_start + 0.4).min(duration);
        let target = mov.win_pct_white as f64;
        if anim_start > cursor {
            write_bar(&mut out, cursor, anim_start, previous);
        }
        let steps = 10;
        for step in 1..=steps {
            let from = anim_start + (anim_end - anim_start) * (step - 1) as f64 / steps as f64;
            let to = anim_start + (anim_end - anim_start) * step as f64 / steps as f64;
            let value = previous + (target - previous) * step as f64 / steps as f64;
            write_bar(&mut out, from, to + 0.001, value);
        }
        cursor = anim_end;
        previous = target;

        let until = review
            .moves
            .get(index + 1)
            .map(|next| (next.start - review.start).clamp(0.0, duration))
            .unwrap_or(duration);
        let log = log_text(&review.moves, index);
        write_event(
            &mut out,
            1,
            start + 0.05,
            until,
            "Log",
            &format!("{{\\an7\\pos(60,1400)}}{log}"),
        );

        let (r, g, b) = mov.judgment.color_rgb();
        let color = format!("&H{b:02X}{g:02X}{r:02X}&");
        let badge_start = start + 0.05;
        write_event(
            &mut out,
            3,
            badge_start,
            until,
            "Badge",
            &format!(
                "{{\\an5\\pos(900,1460)\\p1\\c{color}\\fad(80,0)\\fscx70\\fscy70\\t(0,150,\\fscx100\\fscy100)}}m 0 -72 b 40 -72 72 -40 72 0 b 72 40 40 72 0 72 b -40 72 -72 40 -72 0 b -72 -40 -40 -72 0 -72"
            ),
        );
        write_event(
            &mut out,
            4,
            badge_start,
            until,
            "Badge",
            &format!(
                "{{\\an5\\pos(900,1460)\\fad(80,0)\\fscx70\\fscy70\\t(0,150,\\fscx100\\fscy100)}}{}",
                mov.judgment.symbol()
            ),
        );
        write_event(
            &mut out,
            4,
            badge_start,
            until,
            "BadgeLabel",
            &format!(
                "{{\\an5\\pos(900,1552)\\fad(80,0)}}{}",
                mov.judgment.label_ru()
            ),
        );
        write_event(
            &mut out,
            2,
            start + 0.15,
            until,
            "Comment",
            &format!(
                "{{\\an5\\pos(540,1650)\\fad(150,100)}}{}",
                wrap(&mov.comment, 42, 2)
            ),
        );

        let percentage = mov.win_pct_white.min(100);
        let next_anim_end = review
            .moves
            .get(index + 1)
            .map(|next| {
                let next_start = (next.start - review.start).clamp(0.0, duration);
                let next_end = (next.end - review.start).clamp(next_start, duration);
                ((next_start + 0.25).max(next_end - 0.15).min(duration) + 0.4).min(duration)
            })
            .unwrap_or(duration);
        write_event(
            &mut out,
            5,
            anim_end,
            next_anim_end,
            "Percent",
            &format!("{{\\an7\\pos(60,96)\\fs30}}{percentage}%"),
        );
        write_event(
            &mut out,
            5,
            anim_end,
            next_anim_end,
            "Percent",
            &format!("{{\\an9\\pos(1020,96)\\fs30}}{}%", 100 - percentage),
        );
    }
    if cursor < duration {
        write_bar(&mut out, cursor, duration, previous);
    }

    let result_start = (duration - 1.5).max(0.0);
    let result_text = crate::clips::escape(&review.result);
    let comment = crate::clips::escape(&review.final_comment);
    write_event(
        &mut out,
        6,
        result_start,
        duration,
        "Result",
        &format!("{{\\an5\\pos(540,1240)\\fad(200,300)}}{result_text}\\N{comment}"),
    );
    write_bar(
        &mut out,
        result_start,
        duration,
        if review.result == "1-0" { 100.0 } else { 0.0 },
    );

    Ok(out)
}

fn write_event(out: &mut String, layer: u8, start: f64, end: f64, style: &str, text: &str) {
    let start = start.max(0.0);
    let end = end.max(start + 0.01);
    let _ = writeln!(
        out,
        "Dialogue: {layer},{},{},{style},,0,0,0,,{text}",
        ass_time(start),
        ass_time(end)
    );
}

fn write_bar(out: &mut String, start: f64, end: f64, percent: f64) {
    let width = (960.0 * percent.clamp(0.0, 100.0) / 100.0).round() as i32;
    if width <= 0 {
        return;
    }
    write_event(
        out,
        1,
        start,
        end,
        "Bar",
        &format!(
            "{{\\pos(0,0)\\p1\\c&HF2F2F2&}}m 60 130 l {} 130 {} 166 60 166",
            60 + width,
            60 + width
        ),
    );
}

fn ass_time(seconds: f64) -> String {
    let total = seconds.max(0.0);
    let hours = (total / 3600.0) as u32;
    let minutes = ((total % 3600.0) / 60.0) as u32;
    let secs = total % 60.0;
    format!("{hours}:{minutes:02}:{secs:05.2}")
}

fn log_text(moves: &[ChessMove], index: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut move_number = 1;
    let mut position = 0;
    while position <= index && position < moves.len() {
        let mut line = format!("{move_number}. {}", moves[position].san);
        if position + 1 <= index && position + 1 < moves.len() {
            line.push(' ');
            line.push_str(&moves[position + 1].san);
        }
        lines.push(crate::clips::escape(&line));
        move_number += 1;
        position += 2;
    }
    lines.reverse();
    lines.truncate(3);
    lines.reverse();
    lines.join("\\N")
}

fn wrap(text: &str, width: usize, max_lines: usize) -> String {
    let escaped = crate::clips::escape(text);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in escaped.split_whitespace() {
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > width {
            lines.push(current);
            current = String::new();
            if lines.len() >= max_lines {
                break;
            }
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if lines.len() < max_lines && !current.is_empty() {
        lines.push(current);
    }
    lines.join("\\N")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::{ChessMove, ChessReview, Judgment, Side};

    fn review() -> ChessReview {
        ChessReview {
            transcript_id: "t".into(),
            start: 0.0,
            end: 10.0,
            white_name: "Аня".into(),
            black_name: "Борис".into(),
            white_speaker: Some(0),
            black_speaker: Some(1),
            result: "1-0".into(),
            final_comment: "Мат. 1–0.".into(),
            moves: vec![ChessMove {
                index: 0,
                side: Side::White,
                san: "e4".into(),
                judgment: Judgment::Best,
                eval_cp: 25,
                win_pct_white: 52,
                start: 1.0,
                end: 3.0,
                text: "Привет".into(),
                comment: "Захват центра.".into(),
            }],
            created_at: String::new(),
            model: "test".into(),
        }
    }

    #[test]
    fn ass_has_overlay_and_escaped_text() {
        let ass = build_ass(&review()).unwrap();
        assert!(ass.contains("Аня"));
        assert!(ass.contains("e4"));
        assert!(ass.contains("\\pos(900,1460)"));
        assert!(ass.contains("1-0"));
    }

    #[test]
    fn ass_times_are_inside_clip() {
        let ass = build_ass(&review()).unwrap();
        assert!(ass.contains("0:00:10.00"));
    }
}
