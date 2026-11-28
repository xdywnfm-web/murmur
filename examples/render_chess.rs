use murmur::chess::{ChessMove, ChessReview, Judgment, Side};
use murmur::transcript::{Segment, Transcript};

fn main() -> anyhow::Result<()> {
    let source = std::env::args().nth(1).expect("video");
    let transcript = Transcript {
        id: "test".into(),
        title: "Chess test".into(),
        source_path: source,
        model: "test".into(),
        language: None,
        duration: Some(4.0),
        created_at: String::new(),
        segments: vec![Segment {
            start: 0.0,
            end: 4.0,
            text: "тест".into(),
            speaker: Some(0),
            words: None,
        }],
        analysis: None,
        playback_path: None,
        chess_review: Some(ChessReview {
            transcript_id: "test".into(),
            start: 0.0,
            end: 4.0,
            white_name: "Аня".into(),
            black_name: "Борис".into(),
            white_speaker: Some(0),
            black_speaker: Some(1),
            result: "1-0".into(),
            final_comment: "Мат. 1–0.".into(),
            moves: vec![
                ChessMove {
                    index: 0,
                    side: Side::White,
                    san: "e4".into(),
                    judgment: Judgment::Best,
                    eval_cp: 25,
                    win_pct_white: 52,
                    start: 0.1,
                    end: 1.0,
                    text: "раз".into(),
                    comment: "Захват центра.".into(),
                },
                ChessMove {
                    index: 1,
                    side: Side::Black,
                    san: "e5".into(),
                    judgment: Judgment::Good,
                    eval_cp: 15,
                    win_pct_white: 51,
                    start: 1.1,
                    end: 2.0,
                    text: "два".into(),
                    comment: "Симметричный ответ.".into(),
                },
                ChessMove {
                    index: 2,
                    side: Side::White,
                    san: "Bc4".into(),
                    judgment: Judgment::Brilliant,
                    eval_cp: 150,
                    win_pct_white: 62,
                    start: 2.1,
                    end: 3.0,
                    text: "три".into(),
                    comment: "Готовит ловушку.".into(),
                },
                ChessMove {
                    index: 3,
                    side: Side::Black,
                    san: "Nf6".into(),
                    judgment: Judgment::Blunder,
                    eval_cp: -350,
                    win_pct_white: 82,
                    start: 3.1,
                    end: 3.9,
                    text: "четыре".into(),
                    comment: "Зевок. Он не увидел мат.".into(),
                },
            ],
            created_at: String::new(),
            model: "test".into(),
        }),
    };
    let path = murmur::chess_render::render(&transcript, "Chess test", true, |p, s| {
        eprintln!("{:>3.0}% {}", p * 100.0, s);
    })?;
    println!("{}", path.display());
    Ok(())
}
