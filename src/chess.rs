use anyhow::{bail, Context, Result};
use chess::{Board, BoardStatus, ChessMove as EngineMove, MoveGen, Piece};
use serde::{Deserialize, Serialize};

use crate::transcript::{Segment, Transcript};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    White,
    Black,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Judgment {
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Book,
    Inaccuracy,
    Mistake,
    Blunder,
    Miss,
    Mate,
    Resign,
}

impl Judgment {
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Brilliant => "Блестяще",
            Self::Great => "Отлично",
            Self::Best => "Лучший ход",
            Self::Excellent => "Превосходно",
            Self::Good => "Хорошо",
            Self::Book => "По теории",
            Self::Inaccuracy => "Неточность",
            Self::Mistake => "Ошибка",
            Self::Blunder => "Зевок",
            Self::Miss => "Упущение",
            Self::Mate => "Мат",
            Self::Resign => "Сдача",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Brilliant => "!!",
            Self::Great => "!",
            Self::Best => "★",
            Self::Excellent | Self::Good => "✓",
            Self::Book => "≡",
            Self::Inaccuracy => "?!",
            Self::Mistake => "?",
            Self::Blunder => "??",
            Self::Miss => "×",
            Self::Mate => "#",
            Self::Resign => "—",
        }
    }

    pub fn color_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Brilliant => (27, 172, 166),
            Self::Great => (92, 139, 176),
            Self::Best => (129, 182, 76),
            Self::Excellent => (163, 193, 74),
            Self::Good => (149, 175, 138),
            Self::Book => (168, 136, 101),
            Self::Inaccuracy => (247, 198, 49),
            Self::Mistake => (255, 164, 89),
            Self::Blunder => (250, 65, 45),
            Self::Miss => (255, 119, 105),
            Self::Mate => (240, 192, 64),
            Self::Resign => (138, 138, 138),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChessMove {
    pub index: usize,
    pub side: Side,
    pub san: String,
    pub judgment: Judgment,
    pub eval_cp: i32,
    pub win_pct_white: u8,
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub comment: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChessReview {
    pub transcript_id: String,
    pub start: f64,
    pub end: f64,
    pub white_name: String,
    pub black_name: String,
    pub white_speaker: Option<u32>,
    pub black_speaker: Option<u32>,
    pub result: String,
    pub final_comment: String,
    pub moves: Vec<ChessMove>,
    pub created_at: String,
    pub model: String,
}

#[derive(Clone, Debug)]
pub struct Turn {
    pub speaker: u32,
    pub text: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Deserialize)]
struct Draft {
    #[serde(default, rename = "result")]
    _result: String,
    #[serde(default)]
    final_comment: String,
    #[serde(default)]
    moves: Vec<DraftMove>,
}

#[derive(Deserialize)]
struct DraftMove {
    index: usize,
    san: String,
    judgment: Judgment,
    eval_cp: i32,
    comment: String,
}

#[derive(Deserialize)]
struct AnnotationDraft {
    #[serde(default, rename = "final_comment")]
    _final_comment: String,
    #[serde(default)]
    moves: Vec<AnnotationMove>,
}

#[derive(Deserialize)]
struct AnnotationMove {
    index: usize,
    judgment: Judgment,
    eval_cp: i32,
    comment: String,
}

pub fn build_turns(segments: &[Segment], start: f64, end: f64) -> Result<Vec<Turn>> {
    if !start.is_finite() || !end.is_finite() || start >= end {
        bail!("Некорректный диапазон");
    }
    let mut source: Vec<(u32, String, f64, f64)> = Vec::new();
    let mut ordered: Vec<&Segment> = segments
        .iter()
        .filter(|segment| segment.end > start && segment.start < end)
        .collect();
    ordered.sort_by(|left, right| {
        left.start
            .partial_cmp(&right.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let generated = !ordered.iter().any(|segment| segment.speaker.is_some());
    let mut previous = None;
    for (index, segment) in ordered.iter().enumerate() {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        let speaker = if generated {
            (index % 2) as u32
        } else {
            segment.speaker.or(previous).unwrap_or(0)
        };
        previous = Some(speaker);
        source.push((
            speaker,
            text.to_string(),
            segment.start.max(start),
            segment.end.min(end),
        ));
    }
    if source.is_empty() {
        bail!("В выбранном диапазоне нет реплик");
    }

    let mut turns = merge_turns(source);
    let mut totals = std::collections::HashMap::<u32, f64>::new();
    for turn in &turns {
        *totals.entry(turn.speaker).or_default() += turn.end - turn.start;
    }
    let mut ranked: Vec<(u32, f64)> = totals.into_iter().collect();
    ranked.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if ranked.len() < 2 {
        bail!("Нужно минимум два спикера. Запишите две дорожки или включите диаризацию.");
    }
    let keep: Vec<u32> = ranked
        .into_iter()
        .take(2)
        .map(|(speaker, _)| speaker)
        .collect();
    turns.retain(|turn| keep.contains(&turn.speaker));
    turns = merge_turns(
        turns
            .into_iter()
            .map(|turn| (turn.speaker, turn.text, turn.start, turn.end))
            .collect(),
    );
    turns = merge_all_adjacent(turns);
    if turns.len() < 2 || turns[0].speaker == turns[1].speaker {
        bail!("Не удалось разделить двух спикеров");
    }

    if turns.len() < 4 {
        bail!("Слишком короткая сцена: нужно минимум 4 реплики");
    }
    if turns.len() > 14 {
        bail!(
            "Слишком много реплик: {} (максимум 14). Сузьте диапазон.",
            turns.len()
        );
    }
    Ok(turns)
}

fn merge_all_adjacent(turns: Vec<Turn>) -> Vec<Turn> {
    let mut merged: Vec<Turn> = Vec::new();
    for turn in turns {
        if let Some(last) = merged.last_mut() {
            if last.speaker == turn.speaker {
                last.text.push(' ');
                last.text.push_str(&turn.text);
                last.end = turn.end;
                continue;
            }
        }
        merged.push(turn);
    }
    merged
}

fn merge_turns(mut turns: Vec<(u32, String, f64, f64)>) -> Vec<Turn> {
    loop {
        let mut merged: Vec<Turn> = Vec::with_capacity(turns.len());
        let mut changed = false;
        for (speaker, text, start, end) in turns {
            if let Some(last) = merged.last_mut() {
                if last.speaker == speaker && start - last.end < 0.35 {
                    last.text.push(' ');
                    last.text.push_str(&text);
                    last.end = end;
                    changed = true;
                    continue;
                }
            }
            merged.push(Turn {
                speaker,
                text,
                start,
                end,
            });
        }
        if !changed {
            return merged;
        }
        turns = merged
            .into_iter()
            .map(|turn| (turn.speaker, turn.text, turn.start, turn.end))
            .collect();
    }
}

pub fn win_pct(eval_cp: i32) -> u8 {
    let value = 50.0 + 50.0 * (2.0 / (1.0 + (-0.00368208 * eval_cp as f64).exp()) - 1.0);
    value.round().clamp(0.0, 100.0) as u8
}

const SYSTEM_PROMPT: &str = "Ты — шахматный комментатор. Тебе дают расшифровку диалога из фильма или сериала: список реплик с индексами и говорящими. Разбери этот диалог как шахматную партию.\n\nПравила:\n1. Говорящий с первой репликой играет белыми, второй — чёрными. Стороны чередуются строго: белые, чёрные, белые, чёрные...\n2. Каждой реплике соответствует ровно один шахматный ход в нотации SAN. Ходы должны быть легальными при игре с начальной позиции в указанном порядке.\n3. Тон хода соответствует тону реплики: агрессия — активный ход или жертва; осторожность — укрепление или рокировка; слабость — отступление; пустая фраза — тихий ход пешкой.\n4. Каждому ходу присвой оценку: brilliant, great, best, excellent, good, book, inaccuracy, mistake, blunder, miss, mate, resign. Используй 5–7 категорий на партию, не все сразу. Ровно один blunder или mistake в середине-конце партии, примерно на 60–75% реплик — это перелом.\n5. Последняя реплика — добивающая: ход ставит мат (суффикс #) либо партия заканчивается сдачей (judgment = resign). В случае resign ход всё равно должен быть легальным, но не матом.\n6. После каждого хода укажи eval_cp — оценку позиции в сантипешках с точки зрения белых, целое от -1500 до 1500. Мат = 10000 или -10000. Оценка должна соответствовать ярлыку: blunder резко ухудшает позицию стороны, brilliant резко улучшает.\n7. Комментарий к ходу — одна строка на русском, до 45 символов, настоящее время, стиль шахматного стримера, без оскорблений и без пересказа реплики. Примеры: «Захват центра. Сразу давит.», «Зевок. Он не увидел мат.», «Единственный ход. И он его находит.»\n8. Не добавляй реплики, которых нет во входе. Не пропускай реплики. Количество ходов должно быть равно количеству реплик.\n9. Ответ — только JSON по схеме, без markdown и пояснений.";

fn schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["result", "moves", "final_comment"],
        "properties": {
            "result": {"type": "string", "enum": ["1-0", "0-1"]},
            "final_comment": {"type": "string", "minLength": 3, "maxLength": 50},
            "moves": {
                "type": "array",
                "minItems": 4,
                "maxItems": 14,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["index", "san", "judgment", "eval_cp", "comment"],
                    "properties": {
                        "index": {"type": "integer", "minimum": 0, "maximum": 13},
                        "san": {"type": "string", "minLength": 2, "maxLength": 10},
                        "judgment": {"type": "string", "enum": ["brilliant", "great", "best", "excellent", "good", "book", "inaccuracy", "mistake", "blunder", "miss", "mate", "resign"]},
                        "eval_cp": {"type": "integer", "minimum": -10000, "maximum": 10000},
                        "comment": {"type": "string", "minLength": 3, "maxLength": 50}
                    }
                }
            }
        }
    })
}

const ANNOTATION_PROMPT: &str = "Ты — шахматный комментатор. Тебе дают готовую легальную шахматную партию: реплики диалога и уже выбранные ходы SAN. Ходы менять нельзя.\n\nДля каждого хода верни оценку, eval_cp и короткий комментарий на русском.\n\nПравила:\n1. Не меняй, не добавляй и не пропускай ходы. Количество ответов равно количеству реплик.\n2. Оценка: brilliant, great, best, excellent, good, book, inaccuracy, mistake, blunder, miss, mate, resign.\n3. Используй 4–7 разных категорий, не все одинаковые. Одна ошибка или зевок в середине-конце — перелом.\n4. eval_cp — целое от -1500 до 1500 с точки зрения белых. Мат ±10000. Последний ход — мат или сдача.\n5. Комментарий — одна строка до 45 символов, настоящее время, стиль шахматного стримера. Не пиши «Невозможно», «?» или пустоту.\n6. Ответ — только JSON по схеме.";

fn annotation_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["moves", "final_comment"],
        "properties": {
            "final_comment": {"type": "string", "minLength": 3, "maxLength": 50},
            "moves": {
                "type": "array",
                "minItems": 4,
                "maxItems": 14,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["index", "judgment", "eval_cp", "comment"],
                    "properties": {
                        "index": {"type": "integer", "minimum": 0, "maximum": 13},
                        "judgment": {"type": "string", "enum": ["brilliant", "great", "best", "excellent", "good", "book", "inaccuracy", "mistake", "blunder", "miss", "mate", "resign"]},
                        "eval_cp": {"type": "integer", "minimum": -10000, "maximum": 10000},
                        "comment": {"type": "string", "minLength": 3, "maxLength": 50}
                    }
                }
            }
        }
    })
}

#[derive(Clone, Debug)]
struct Annotation {
    judgment: Judgment,
    eval_cp: i32,
    comment: String,
}

pub fn generate(
    transcript: &Transcript,
    start: f64,
    end: f64,
    white_name: &str,
    black_name: &str,
    base_url: &str,
    model: &str,
    mut progress: impl FnMut(f32, &str),
) -> Result<ChessReview> {
    if start >= end {
        bail!("Некорректный диапазон");
    }
    let source = std::path::Path::new(&transcript.source_path);
    if !source.is_file() {
        bail!("Исходный файл не найден: {}", source.display());
    }
    if !crate::audio::probe_has_video(source).unwrap_or(false) {
        bail!("Для шахматного разбора нужен видеофайл");
    }
    progress(0.05, "Подготовка реплик...");
    let turns = build_turns(&transcript.segments, start, end)?;
    let white_speaker = turns[0].speaker;
    let black_speaker = turns[1].speaker;
    let white = clean_name(white_name, white_speaker);
    let black = clean_name(black_name, black_speaker);
    let planned = plan_game(&turns);

    let payload = serde_json::json!(turns
        .iter()
        .enumerate()
        .map(|(index, turn)| serde_json::json!({
            "index": index,
            "speaker": format!("Спикер {}", turn.speaker + 1),
            "text": turn.text,
            "move": planned.get(index).map(|(_, san)| san.clone()).unwrap_or_default(),
        }))
        .collect::<Vec<_>>());
    let user = format!(
        "Игроки: белые — {white}, чёрные — {black}.\nРеплики и ходы (JSON): {payload}\nВерни JSON строго по схеме. Оценок должно быть ровно {}, индексы 0..{}.",
        turns.len(),
        turns.len() - 1
    );
    progress(0.20, "Запрос к модели...");
    let raw = crate::ai::complete(
        base_url,
        model,
        ANNOTATION_PROMPT,
        &user,
        Some(annotation_schema()),
        0.3,
    );
    let annotations = match raw {
        Ok(raw) => {
            save_debug(&raw);
            parse_annotations(&raw, turns.len())
                .unwrap_or_else(|_| fallback_annotations(&planned, &turns))
        }
        Err(_) => fallback_annotations(&planned, &turns),
    };
    if annotations.len() != turns.len()
        || annotations
            .iter()
            .all(|a| a.judgment == annotations[0].judgment)
        || annotations.iter().all(|a| a.eval_cp == 0)
        || annotations.iter().all(|a| a.comment == "Невозможно")
    {
        return build_review(
            transcript,
            start,
            end,
            &turns,
            &planned,
            &fallback_annotations(&planned, &turns),
            &white,
            &black,
            white_speaker,
            black_speaker,
            model,
            progress,
        );
    }
    build_review(
        transcript,
        start,
        end,
        &turns,
        &planned,
        &annotations,
        &white,
        &black,
        white_speaker,
        black_speaker,
        model,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_review(
    transcript: &Transcript,
    start: f64,
    end: f64,
    turns: &[Turn],
    planned: &[(EngineMove, String)],
    annotations: &[Annotation],
    white: &str,
    black: &str,
    white_speaker: u32,
    black_speaker: u32,
    model: &str,
    mut progress: impl FnMut(f32, &str),
) -> Result<ChessReview> {
    let mut board = Board::default();
    let mut review_moves = Vec::with_capacity(turns.len());
    let mut last_eval = 0;
    for (index, turn) in turns.iter().enumerate() {
        let Some((parsed, san)) = planned.get(index) else {
            continue;
        };
        let next = board.make_move_new(*parsed);
        let side = if index % 2 == 0 {
            Side::White
        } else {
            Side::Black
        };
        let annotation = annotations
            .get(index)
            .cloned()
            .unwrap_or_else(|| Annotation {
                judgment: Judgment::Good,
                eval_cp: 0,
                comment: "Спокойный развивающий ход.".into(),
            });
        let mut judgment = annotation.judgment;
        let mut eval_cp = annotation.eval_cp.clamp(-10_000, 10_000);
        if next.status() == BoardStatus::Checkmate {
            judgment = Judgment::Mate;
            eval_cp = if side == Side::White { 10_000 } else { -10_000 };
        } else if index + 1 == turns.len() {
            judgment = Judgment::Resign;
            eval_cp = if side == Side::White { -10_000 } else { 10_000 };
        } else if judgment == Judgment::Mate {
            judgment = Judgment::Good;
        }
        last_eval = eval_cp;
        review_moves.push(ChessMove {
            index,
            side,
            san: san.clone(),
            judgment,
            eval_cp,
            win_pct_white: if eval_cp == 10_000 {
                100
            } else if eval_cp == -10_000 {
                0
            } else {
                win_pct(eval_cp)
            },
            start: turn.start,
            end: turn.end,
            text: turn.text.clone(),
            comment: clean_text(&annotation.comment, 50),
        });
        board = next;
    }
    let last = review_moves.last().context("Нет ходов")?;
    let result = if board.status() == BoardStatus::Checkmate {
        if last.side == Side::White {
            "1-0"
        } else {
            "0-1"
        }
        .to_string()
    } else if last.judgment == Judgment::Resign {
        if last.side == Side::White {
            "0-1"
        } else {
            "1-0"
        }
        .to_string()
    } else if last_eval >= 0 {
        "1-0".to_string()
    } else {
        "0-1".to_string()
    };
    let final_comment = if review_moves.len() == turns.len() {
        clean_text(
            &format!(
                "{result}. {}",
                annotations
                    .last()
                    .map(|a| a.comment.as_str())
                    .unwrap_or("Партия окончена.")
            ),
            50,
        )
    } else {
        format!("{result}.")
    };
    progress(1.0, "Разбор готов");
    Ok(ChessReview {
        transcript_id: transcript.id.clone(),
        start,
        end,
        white_name: white.to_string(),
        black_name: black.to_string(),
        white_speaker: Some(white_speaker),
        black_speaker: Some(black_speaker),
        result,
        final_comment,
        moves: review_moves,
        created_at: chrono::Local::now().to_rfc3339(),
        model: model.to_string(),
    })
}

fn parse_annotations(raw: &str, count: usize) -> Result<Vec<Annotation>> {
    let text = crate::ai::extract_json(raw);
    let mut draft: AnnotationDraft =
        serde_json::from_str(text).context("Не удалось разобрать ответ модели")?;
    if draft.moves.len() != count {
        bail!("Нужно ровно {count} оценок");
    }
    draft.moves.sort_by_key(|mv| mv.index);
    let mut result = Vec::with_capacity(count);
    for (expected, mv) in draft.moves.iter().enumerate() {
        if mv.index != expected {
            bail!("Индексы оценок должны идти 0..{}", count - 1);
        }
        result.push(Annotation {
            judgment: mv.judgment,
            eval_cp: mv.eval_cp,
            comment: clean_text(&mv.comment, 50),
        });
    }
    Ok(result)
}

fn fallback_annotations(planned: &[(EngineMove, String)], turns: &[Turn]) -> Vec<Annotation> {
    let mut board = Board::default();
    let mut result = Vec::with_capacity(planned.len());
    for (index, (mv, san)) in planned.iter().enumerate() {
        let next = board.make_move_new(*mv);
        let last = index + 1 == planned.len();
        let (judgment, eval_cp) = if next.status() == BoardStatus::Checkmate {
            (
                Judgment::Mate,
                if index % 2 == 0 { 10_000 } else { -10_000 },
            )
        } else if last {
            (
                Judgment::Resign,
                if index % 2 == 0 { -10_000 } else { 10_000 },
            )
        } else if next.checkers().popcnt() > 0 {
            (Judgment::Great, material_cp(&next))
        } else if board.piece_on(mv.get_dest()).is_some() {
            (Judgment::Best, material_cp(&next))
        } else if index * 4 >= planned.len() * 3 {
            (Judgment::Mistake, material_cp(&next) - 80)
        } else {
            (Judgment::Good, material_cp(&next))
        };
        let comment = if next.status() == BoardStatus::Checkmate {
            "Мат. Партия окончена.".to_string()
        } else if last {
            "Соперник не выдерживает. Сдача.".to_string()
        } else if san.contains("O-O") {
            "Рокировка. Король в безопасности.".to_string()
        } else if san.contains('x') {
            "Взятие. Позиция меняется.".to_string()
        } else if san.contains('+') {
            "Шах. Давление растёт.".to_string()
        } else if judgment == Judgment::Mistake {
            "Ошибка. Позиция проседает.".to_string()
        } else if turn_is_opening(turns.get(index)) {
            "Захват центра. Сразу давит.".to_string()
        } else {
            "Спокойный развивающий ход.".to_string()
        };
        result.push(Annotation {
            judgment,
            eval_cp,
            comment,
        });
        board = next;
    }
    result
}

fn turn_is_opening(turn: Option<&Turn>) -> bool {
    turn.map(|turn| turn.text.len() < 90).unwrap_or(false)
}

fn material_cp(board: &Board) -> i32 {
    let fen = board.to_string();
    let placement = fen.split(' ').next().unwrap_or("");
    let mut score = 0;
    for ch in placement.chars() {
        let value = match ch.to_ascii_lowercase() {
            'p' => 100,
            'n' | 'b' => 300,
            'r' => 500,
            'q' => 900,
            _ => 0,
        };
        if ch.is_ascii_uppercase() {
            score += value
        } else {
            score -= value
        }
    }
    score.clamp(-1500, 1500)
}

fn plan_game(turns: &[Turn]) -> Vec<(EngineMove, String)> {
    let mut board = Board::default();
    let mut result = Vec::with_capacity(turns.len());
    for (index, turn) in turns.iter().enumerate() {
        let last = index + 1 == turns.len();
        let legal: Vec<EngineMove> = MoveGen::new_legal(&board).collect();
        if legal.is_empty() {
            break;
        }
        let mut pool: Vec<EngineMove> = if last {
            legal
                .iter()
                .copied()
                .filter(|mv| board.make_move_new(*mv).status() == BoardStatus::Checkmate)
                .collect()
        } else {
            legal
                .iter()
                .copied()
                .filter(|mv| board.make_move_new(*mv).status() != BoardStatus::Checkmate)
                .collect()
        };
        if pool.is_empty() {
            pool = legal.clone();
        }
        let chosen = pool
            .into_iter()
            .max_by(|left, right| {
                let left_score = score_move(&board, *left, turn);
                let right_score = score_move(&board, *right, turn);
                left_score.cmp(&right_score).then_with(|| {
                    to_san(&board, *left, &board.make_move_new(*left)).cmp(&to_san(
                        &board,
                        *right,
                        &board.make_move_new(*right),
                    ))
                })
            })
            .unwrap_or(legal[0]);
        let next = board.make_move_new(chosen);
        result.push((chosen, to_san(&board, chosen, &next)));
        board = next;
    }
    result
}

fn score_move(board: &Board, mv: EngineMove, turn: &Turn) -> i32 {
    let next = board.make_move_new(mv);
    let text = turn.text.to_lowercase();
    let aggressive = [
        "уб",
        "дуэль",
        "вызов",
        "смерт",
        "дурак",
        "оскорб",
        "стрел",
        "кров",
    ]
    .iter()
    .any(|word| text.contains(word));
    let cautious = ["простите", "позвольте", "князь", "сударь", "извольте"]
        .iter()
        .any(|word| text.contains(word));
    let mut score = 0;
    if next.checkers().popcnt() > 0 {
        score += if aggressive { 300 } else { 80 };
    }
    if board.piece_on(mv.get_dest()).is_some() {
        score += if aggressive { 220 } else { 120 };
    }
    if let Some(piece) = board.piece_on(mv.get_source()) {
        match piece {
            Piece::Pawn => score += 60,
            Piece::Knight | Piece::Bishop => score += 50,
            Piece::Queen if !cautious => score += 20,
            _ => {}
        }
    }
    let dest = format!("{}", mv.get_dest());
    if dest == "e4" || dest == "d4" || dest == "e5" || dest == "d5" {
        score += 70;
    }
    if cautious && board.piece_on(mv.get_source()) == Some(Piece::King) {
        score += 90;
    }
    score
}

#[allow(dead_code)]
fn generate_legacy(
    transcript: &Transcript,
    start: f64,
    end: f64,
    white_name: &str,
    black_name: &str,
    base_url: &str,
    model: &str,
    mut progress: impl FnMut(f32, &str),
) -> Result<ChessReview> {
    if start >= end {
        bail!("Некорректный диапазон");
    }
    let source = std::path::Path::new(&transcript.source_path);
    if !source.is_file() {
        bail!("Исходный файл не найден: {}", source.display());
    }
    if !crate::audio::probe_has_video(source).unwrap_or(false) {
        bail!("Для шахматного разбора нужен видеофайл");
    }
    progress(0.05, "Подготовка реплик...");
    let turns = build_turns(&transcript.segments, start, end)?;
    let white_speaker = turns[0].speaker;
    let black_speaker = turns[1].speaker;
    let white = clean_name(white_name, white_speaker);
    let black = clean_name(black_name, black_speaker);

    let payload = serde_json::json!(turns
        .iter()
        .enumerate()
        .map(|(index, turn)| serde_json::json!({
            "index": index,
            "speaker": format!("Спикер {}", turn.speaker + 1),
            "text": turn.text,
        }))
        .collect::<Vec<_>>());
    let user = format!(
        "Игроки: белые — {white}, чёрные — {black}.\nРеплики (JSON): {}\nВерни JSON строго по схеме. Ходов должно быть ровно {}, индексы 0..{}.",
        payload,
        turns.len(),
        turns.len() - 1
    );

    let mut raw = crate::ai::complete(base_url, model, SYSTEM_PROMPT, &user, Some(schema()), 0.3)?;
    save_debug(&raw);
    progress(0.55, "Проверка ходов...");
    let mut draft = parse_draft(&raw)?;
    let mut resolved = None;
    for attempt in 0..=2 {
        match validate_draft(&draft, &turns) {
            Ok(moves) => {
                resolved = Some(moves);
                break;
            }
            Err(error) if attempt < 2 => {
                let repair = format!(
                    "Исправь ответ. Ошибка: {error}\nВерни весь JSON заново, ровно {} ходов, индексы 0..{}.",
                    turns.len(),
                    turns.len() - 1
                );
                let next = crate::ai::complete(
                    base_url,
                    model,
                    SYSTEM_PROMPT,
                    &format!("{user}\n\n{repair}"),
                    Some(schema()),
                    0.2,
                )?;
                raw = next;
                save_debug(&raw);
                draft = parse_draft(&raw)?;
            }
            Err(_) => break,
        }
    }
    let moves = resolved.unwrap_or_else(|| fallback(&draft, &turns));
    if moves.len() != turns.len() {
        bail!("Модель вернула неверное количество ходов");
    }

    progress(0.85, "Сборка разбора...");
    let mut last_eval = 0;
    let mut review_moves = Vec::with_capacity(turns.len());
    let mut board = Board::default();
    for (index, (draft_move, turn)) in draft.moves.iter().zip(turns.iter()).enumerate() {
        let (parsed, san) = &moves[index];
        let next = board.make_move_new(*parsed);
        let side = if index % 2 == 0 {
            Side::White
        } else {
            Side::Black
        };
        let mut eval_cp = draft_move.eval_cp.clamp(-10_000, 10_000);
        let judgment = if next.status() == BoardStatus::Checkmate {
            eval_cp = if side == Side::White { 10_000 } else { -10_000 };
            Judgment::Mate
        } else {
            draft_move.judgment
        };
        if judgment == Judgment::Resign {
            eval_cp = if side == Side::White { -10_000 } else { 10_000 };
        }
        last_eval = eval_cp;
        review_moves.push(ChessMove {
            index,
            side,
            san: san.clone(),
            judgment,
            eval_cp,
            win_pct_white: if eval_cp == 10_000 {
                100
            } else if eval_cp == -10_000 {
                0
            } else {
                win_pct(eval_cp)
            },
            start: turn.start,
            end: turn.end,
            text: turn.text.clone(),
            comment: clean_text(&draft_move.comment, 50),
        });
        board = next;
    }
    let last = review_moves.last().context("Нет ходов")?;
    let result = if board.status() == BoardStatus::Checkmate {
        if last.side == Side::White {
            "1-0"
        } else {
            "0-1"
        }
        .to_string()
    } else if last.judgment == Judgment::Resign {
        if last.side == Side::White {
            "0-1"
        } else {
            "1-0"
        }
        .to_string()
    } else if last_eval >= 0 {
        "1-0".to_string()
    } else {
        "0-1".to_string()
    };
    progress(1.0, "Разбор готов");
    Ok(ChessReview {
        transcript_id: transcript.id.clone(),
        start,
        end,
        white_name: white,
        black_name: black,
        white_speaker: Some(white_speaker),
        black_speaker: Some(black_speaker),
        result,
        final_comment: clean_text(&draft.final_comment, 50),
        moves: review_moves,
        created_at: chrono::Local::now().to_rfc3339(),
        model: model.to_string(),
    })
}

fn save_debug(raw: &str) {
    let dir = crate::paths::temp_dir().join("chess");
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("last-llm.json"), raw);
    }
}

fn clean_name(value: &str, speaker: u32) -> String {
    let value = value.trim();
    if value.is_empty() {
        format!("Спикер {}", speaker + 1)
    } else {
        value.chars().take(24).collect()
    }
}

fn clean_text(value: &str, max: usize) -> String {
    let value = value
        .replace('\n', " ")
        .replace('\r', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let value: String = value.chars().take(max).collect();
    if value.is_empty() {
        "Позиция понятна.".to_string()
    } else {
        value
    }
}

fn parse_draft(raw: &str) -> Result<Draft> {
    let text = crate::ai::extract_json(raw);
    let mut draft: Draft =
        serde_json::from_str(text).context("Не удалось разобрать ответ модели")?;
    draft.moves.sort_by_key(|mv| mv.index);
    Ok(draft)
}

type ResolvedMove = (EngineMove, String);

fn validate_draft(draft: &Draft, turns: &[Turn]) -> Result<Vec<ResolvedMove>> {
    if draft.moves.len() != turns.len() {
        bail!("Нужно ровно {} ходов", turns.len());
    }
    let mut seen = vec![false; turns.len()];
    for mv in &draft.moves {
        if mv.index >= turns.len() || seen[mv.index] {
            bail!("Индексы ходов должны идти 0..{}", turns.len() - 1);
        }
        seen[mv.index] = true;
    }
    let mut board = Board::default();
    let mut result = Vec::with_capacity(turns.len());
    for (index, mv) in draft.moves.iter().enumerate() {
        let san = normalize_san(&mv.san);
        let parsed = EngineMove::from_san(&board, &san).map_err(|_| {
            let legal: Vec<String> = MoveGen::new_legal(&board).map(|m| m.to_string()).collect();
            anyhow::anyhow!(
                "Ход {} ({}) нелегален. FEN: {}. Легальные: {}",
                index,
                mv.san,
                board,
                legal.join(" ")
            )
        })?;
        let next = board.make_move_new(parsed);
        result.push((parsed, to_san(&board, parsed, &next)));
        board = next;
    }
    Ok(result)
}

fn fallback(draft: &Draft, turns: &[Turn]) -> Vec<ResolvedMove> {
    let mut board = Board::default();
    let mut result = Vec::with_capacity(turns.len());
    for (index, _turn) in turns.iter().enumerate() {
        let parsed = draft
            .moves
            .get(index)
            .and_then(|mv| EngineMove::from_san(&board, &normalize_san(&mv.san)).ok())
            .or_else(|| choose_legal(&board));
        let Some(parsed) = parsed else {
            break;
        };
        let next = board.make_move_new(parsed);
        result.push((parsed, to_san(&board, parsed, &next)));
        board = next;
        if board.status() == BoardStatus::Checkmate && index + 1 < turns.len() {
            break;
        }
    }
    while result.len() < turns.len() {
        let Some(parsed) = choose_legal(&board) else {
            break;
        };
        let next = board.make_move_new(parsed);
        result.push((parsed, to_san(&board, parsed, &next)));
        board = next;
    }
    result
}

fn choose_legal(board: &Board) -> Option<EngineMove> {
    let mut moves: Vec<EngineMove> = MoveGen::new_legal(board).collect();
    moves.sort_by_key(|mv| {
        let next = board.make_move_new(*mv);
        let check = next.checkers().popcnt() > 0;
        let capture = board.piece_on(mv.get_dest()).is_some();
        let piece = board.piece_on(mv.get_source());
        let score = (if check { 1000 } else { 0 })
            + (if capture { 100 } else { 0 })
            + match piece {
                Some(Piece::Knight) | Some(Piece::Bishop) => 50,
                Some(Piece::Queen) | Some(Piece::Rook) => 30,
                Some(Piece::Pawn) => 10,
                _ => 0,
            };
        std::cmp::Reverse(score)
    });
    moves.into_iter().next()
}

fn normalize_san(value: &str) -> String {
    value
        .trim()
        .replace('0', "O")
        .replace("O-O-O", "O-O-O")
        .trim_end_matches(['+', '#', '!', '?'])
        .trim()
        .to_string()
}

pub fn to_san(board: &Board, mv: EngineMove, next: &Board) -> String {
    let mut san = String::new();
    let src = mv.get_source();
    let dest = mv.get_dest();
    let piece = board.piece_on(src).unwrap_or(Piece::Pawn);
    let castling = piece == Piece::King
        && matches!(
            (src, dest),
            (chess::Square::E1, chess::Square::G1 | chess::Square::C1)
                | (chess::Square::E8, chess::Square::G8 | chess::Square::C8)
        );
    if castling {
        san.push_str(
            if format!("{src}").starts_with('e') && format!("{dest}").contains('g') {
                "O-O"
            } else {
                "O-O-O"
            },
        );
    } else {
        if piece != Piece::Pawn {
            san.push(match piece {
                Piece::Knight => 'N',
                Piece::Bishop => 'B',
                Piece::Rook => 'R',
                Piece::Queen => 'Q',
                Piece::King => 'K',
                Piece::Pawn => ' ',
            });
            let candidates: Vec<EngineMove> = MoveGen::new_legal(board)
                .filter(|other| other.get_dest() == dest && *other != mv)
                .filter(|other| board.piece_on(other.get_source()) == Some(piece))
                .collect();
            if !candidates.is_empty() {
                let file = format!("{src}").chars().next().unwrap_or(' ');
                let rank = format!("{src}").chars().last().unwrap_or(' ');
                let same_file = candidates
                    .iter()
                    .any(|other| format!("{}", other.get_source()).starts_with(file));
                let same_rank = candidates
                    .iter()
                    .any(|other| format!("{}", other.get_source()).ends_with(rank));
                if !same_file {
                    san.push(file);
                } else if !same_rank {
                    san.push(rank);
                } else {
                    san.push(file);
                    san.push(rank);
                }
            }
        }
        let capture = board.piece_on(dest).is_some()
            || (piece == Piece::Pawn
                && format!("{src}").chars().next() != format!("{dest}").chars().next());
        if capture {
            if piece == Piece::Pawn {
                san.push(format!("{src}").chars().next().unwrap_or(' '));
            }
            san.push('x');
        }
        san.push_str(&format!("{dest}"));
        if let Some(promotion) = mv.get_promotion() {
            san.push('=');
            san.push(match promotion {
                Piece::Knight => 'N',
                Piece::Bishop => 'B',
                Piece::Rook => 'R',
                Piece::Queen => 'Q',
                _ => 'Q',
            });
        }
    }
    if next.status() == BoardStatus::Checkmate {
        san.push('#');
    } else if next.checkers().popcnt() > 0 {
        san.push('+');
    }
    san
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Segment;

    fn seg(start: f64, end: f64, speaker: Option<u32>, text: &str) -> Segment {
        Segment {
            start,
            end,
            text: text.to_string(),
            speaker,
            words: None,
        }
    }

    #[test]
    fn merges_same_speaker_and_builds_turns() {
        let segments = vec![
            seg(0.0, 1.0, Some(0), "Привет"),
            seg(1.1, 2.0, Some(0), "как дела"),
            seg(2.1, 3.0, Some(1), "Нормально"),
            seg(3.1, 4.0, Some(0), "Хорошо"),
            seg(4.1, 5.0, Some(1), "Пока"),
        ];
        let turns = build_turns(&segments, 0.0, 5.0).unwrap();
        assert_eq!(turns.len(), 4);
        assert_eq!(turns[0].text, "Привет как дела");
    }

    #[test]
    fn alternates_without_speakers() {
        let segments: Vec<Segment> = (0..5)
            .map(|i| seg(i as f64, i as f64 + 0.8, None, "реплика"))
            .collect();
        let turns = build_turns(&segments, 0.0, 5.0).unwrap();
        assert!(turns.iter().any(|turn| turn.speaker == 0));
        assert!(turns.iter().any(|turn| turn.speaker == 1));
    }

    #[test]
    fn first_two_turns_are_different_speakers() {
        let segments = vec![
            seg(0.0, 1.0, Some(0), "раз"),
            seg(2.0, 3.0, Some(0), "два"),
            seg(4.0, 5.0, Some(1), "три"),
            seg(6.0, 7.0, Some(0), "четыре"),
            seg(8.0, 9.0, Some(1), "пять"),
        ];
        let turns = build_turns(&segments, 0.0, 9.0).unwrap();
        assert_eq!(turns[0].speaker, 0);
        assert_eq!(turns[1].speaker, 1);
    }

    #[test]
    fn rejects_short_scene() {
        let segments = vec![seg(0.0, 1.0, Some(0), "раз"), seg(1.0, 2.0, Some(1), "два")];
        assert!(build_turns(&segments, 0.0, 2.0).is_err());
    }

    #[test]
    fn computes_win_percent() {
        assert_eq!(win_pct(0), 50);
        assert_eq!(win_pct(10_000), 100);
        assert_eq!(win_pct(-10_000), 0);
    }

    #[test]
    fn renders_simple_san() {
        let board = Board::default();
        let mv = EngineMove::from_san(&board, "e4").unwrap();
        let next = board.make_move_new(mv);
        assert_eq!(to_san(&board, mv, &next), "e4");
    }

    #[test]
    fn plans_legal_game_and_fallback_is_not_garbage() {
        let segments: Vec<Segment> = (0..8)
            .map(|i| seg(i as f64, i as f64 + 0.8, Some((i % 2) as u32), "реплика"))
            .collect();
        let turns = build_turns(&segments, 0.0, 8.0).unwrap();
        let planned = plan_game(&turns);
        assert_eq!(planned.len(), turns.len());
        let mut board = Board::default();
        for (mv, _) in &planned {
            assert!(
                EngineMove::from_san(&board, &to_san(&board, *mv, &board.make_move_new(*mv)))
                    .is_ok()
            );
            board = board.make_move_new(*mv);
        }
        let annotations = fallback_annotations(&planned, &turns);
        assert!(annotations
            .iter()
            .any(|a| a.judgment != annotations[0].judgment));
        assert!(annotations
            .iter()
            .all(|a| !a.comment.contains("Невозможно")));
    }
}
