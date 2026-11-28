export interface ModelInfo {
  id: string;
  name: string;
  size_mb: number;
  installed: boolean;
  note: string;
}

export interface Word {
  text: string;
  start: number;
  end: number;
}

export interface Segment {
  start: number;
  end: number;
  text: string;
  speaker?: number;
  words?: Word[];
}

export interface Analysis {
  summary: string;
  key_points: string[];
  action_items: string[];
  chapters: Chapter[];
  highlights: Highlight[];
}

export type Side = 'white' | 'black';

export type Judgment =
  | 'brilliant'
  | 'great'
  | 'best'
  | 'excellent'
  | 'good'
  | 'book'
  | 'inaccuracy'
  | 'mistake'
  | 'blunder'
  | 'miss'
  | 'mate'
  | 'resign';

export interface ChessMove {
  index: number;
  side: Side;
  san: string;
  judgment: Judgment;
  eval_cp: number;
  win_pct_white: number;
  start: number;
  end: number;
  text: string;
  comment: string;
}

export interface ChessReview {
  transcript_id: string;
  start: number;
  end: number;
  white_name: string;
  black_name: string;
  white_speaker?: number;
  black_speaker?: number;
  result: string;
  final_comment: string;
  moves: ChessMove[];
  created_at: string;
  model: string;
}

export interface Chapter {
  start: number;
  title: string;
}

export interface Highlight {
  start: number;
  end: number;
  title: string;
  hook: string;
  score: number;
}

export interface Transcript {
  id: string;
  title: string;
  source_path: string;
  model: string;
  language?: string;
  duration?: number;
  created_at: string;
  segments: Segment[];
  analysis?: Analysis;
  playback_path?: string;
  chess_review?: ChessReview;
}

export interface Progress {
  progress: number;
  status: string;
}
