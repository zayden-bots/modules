use cozy_chess::util::parse_uci_move;
use cozy_chess::{Board, File, GameStatus, Move, Piece, Rank, Square};

use crate::fen::UciMove;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Right,
    Wrong,
    Unreadable,
    /// No piece can make the first move as written.
    Impossible,
    /// Several pieces can make the first move as written.
    Ambiguous,
}

/// A puzzle's start and solution, every move of it legal.
#[derive(Clone, PartialEq, Eq)]
pub struct Line {
    start: Board,
    moves: Vec<Move>,
}

impl Line {
    #[must_use]
    pub fn new(fen: &str, solution: &[UciMove]) -> Option<Self> {
        let mut fields = fen.split_ascii_whitespace();
        let placement = fields.next()?;
        let turn = fields.next()?;
        let castling = fields.next().unwrap_or("-");
        let en_passant = fields.next().unwrap_or("-");
        // The move clocks are left out: they don't matter here, and odd ones don't
        // parse.
        let fen = format!("{placement} {turn} {castling} {en_passant} 0 1");
        let start = Board::from_fen(&fen, false).ok()?;

        let mut board = start.clone();
        let mut moves = Vec::with_capacity(solution.len());
        for mv in solution {
            let mv = parse_uci_move(&board, &mv.to_string()).ok()?;
            board.try_play(mv).ok()?;
            moves.push(mv);
        }
        Some(Self { start, moves })
    }

    /// Takes the solver's own moves, or both sides' moves in full.
    ///
    /// Only what the start position alone gives away is told apart from `Wrong`:
    /// anything about a later move would tell that the moves before it were right.
    #[must_use]
    pub fn check(&self, text: &str) -> Answer {
        let entered: Option<Vec<Notation>> = text
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|token| !token.is_empty())
            .map(Notation::parse)
            .collect();
        let Some(entered) = entered else {
            return Answer::Unreadable;
        };
        let Some(first) = entered.first() else {
            return Answer::Unreadable;
        };
        match first.fitting(&self.start).len() {
            0 => return Answer::Impossible,
            1 => {},
            _ => return Answer::Ambiguous,
        }

        let both_sides = entered.len() == self.moves.len();
        if !both_sides && entered.len() != self.moves.len().div_ceil(2) {
            return Answer::Wrong;
        }

        let mut entered = entered.iter();
        let mut board = self.start.clone();
        for (ply, &expected) in self.moves.iter().enumerate() {
            let own = ply % 2 == 0;
            if own || both_sides {
                let ends = own && ply + 1 == self.moves.len();
                let right = entered.next().is_some_and(|notation| {
                    notation
                        .fitting(&board)
                        .into_iter()
                        .any(|mv| mv == expected || (ends && mates(&board, mv)))
                });
                if !right {
                    return Answer::Wrong;
                }
            }
            if board.try_play(expected).is_err() {
                return Answer::Wrong;
            }
        }
        Answer::Right
    }
}

fn mates(board: &Board, mv: Move) -> bool {
    let mut after = board.clone();
    after.try_play(mv).is_ok() && after.status() == GameStatus::Won
}

/// One move as written, in SAN or UCI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notation {
    Castle {
        long: bool,
    },
    Move {
        /// `None` for bare coordinates, which name no piece.
        piece: Option<Piece>,
        file: Option<File>,
        rank: Option<Rank>,
        to: Square,
        promotion: Option<Piece>,
    },
}

fn piece(c: char) -> Option<Piece> {
    Piece::try_from(c.to_ascii_lowercase()).ok()
}

fn file(c: char) -> Option<File> {
    File::try_from(c.to_ascii_lowercase()).ok()
}

fn rank(c: char) -> Option<Rank> {
    Rank::try_from(c).ok()
}

impl Notation {
    fn parse(token: &str) -> Option<Self> {
        let token = token.trim_end_matches(['+', '#', '!', '?']);
        match token.to_ascii_uppercase().replace('0', "O").as_str() {
            "O-O" => return Some(Self::Castle { long: false }),
            "O-O-O" => return Some(Self::Castle { long: true }),
            _ => {},
        }

        let mut chars: Vec<char> =
            token.chars().filter(|c| !matches!(c, 'x' | 'X' | '-' | '=')).collect();
        let promotion = match chars.last() {
            Some(last) if last.is_ascii_alphabetic() => {
                let promotion = piece(*last)
                    .filter(|piece| !matches!(piece, Piece::Pawn | Piece::King))?;
                chars.pop();
                Some(promotion)
            },
            _ => None,
        };

        // `b` is always the file and `B` the bishop, except that two characters can
        // only be a square.
        let named = match chars.as_slice() {
            [] | [_, _] | ['b', ..] => None,
            [first, ..] => piece(*first),
        };
        let squares = if named.is_some() { chars.get(1..)? } else { &chars };
        let (from_file, from_rank, to_file, to_rank) = match *squares {
            [f, r] => (None, None, f, r),
            [from, f, r] => {
                let (from_file, from_rank) = (file(from), rank(from));
                if from_file.is_none() && from_rank.is_none() {
                    return None;
                }
                (from_file, from_rank, f, r)
            },
            [from_file, from_rank, f, r] => {
                (Some(file(from_file)?), Some(rank(from_rank)?), f, r)
            },
            _ => return None,
        };
        Some(Self::Move {
            piece: named.or_else(|| (squares.len() < 4).then_some(Piece::Pawn)),
            file: from_file,
            rank: from_rank,
            to: Square::new(file(to_file)?, rank(to_rank)?),
            promotion,
        })
    }

    fn fitting(self, board: &Board) -> Vec<Move> {
        let mut moves = Vec::new();
        board.generate_moves(|piece_moves| {
            moves.extend(piece_moves.into_iter().filter(|mv| self.fits(board, *mv)));
            false
        });
        moves
    }

    fn fits(self, board: &Board, mv: Move) -> bool {
        // The library writes castling as the king taking its own rook.
        let castles = board.color_on(mv.to) == Some(board.side_to_move());
        let long = mv.to.file() < mv.from.file();
        match self {
            Self::Castle { long: wanted } => castles && long == wanted,
            Self::Move { piece, file, rank, to, promotion } => {
                let lands = if castles {
                    let file = if long { File::C } else { File::G };
                    Square::new(file, mv.to.rank())
                } else {
                    mv.to
                };
                // A promotion without a piece means a queen.
                let promotes = mv.promotion.map_or_else(
                    || promotion.is_none(),
                    |piece| promotion.unwrap_or(Piece::Queen) == piece,
                );
                to == lands
                    && promotes
                    && piece
                        .is_none_or(|piece| board.piece_on(mv.from) == Some(piece))
                    && file.is_none_or(|file| mv.from.file() == file)
                    && rank.is_none_or(|rank| mv.from.rank() == rank)
            },
        }
    }
}
