use std::fmt;

use crate::error::FenError;

const MAX_FEN_LEN: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    White,
    Black,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub color: Color,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Square {
    file: u8,
    rank: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    squares: [[Option<Piece>; 8]; 8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub board: Board,
    pub turn: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UciMove {
    pub from: Square,
    pub to: Square,
    pub promotion: Option<Role>,
}

impl Color {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::Black => "Black",
        }
    }

    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::White => Self::Black,
            Self::Black => Self::White,
        }
    }
}

impl Role {
    #[must_use]
    pub const fn letter(self) -> char {
        match self {
            Self::Pawn => 'P',
            Self::Knight => 'N',
            Self::Bishop => 'B',
            Self::Rook => 'R',
            Self::Queen => 'Q',
            Self::King => 'K',
        }
    }

    const fn from_letter(c: char) -> Option<Self> {
        match c.to_ascii_uppercase() {
            'P' => Some(Self::Pawn),
            'N' => Some(Self::Knight),
            'B' => Some(Self::Bishop),
            'R' => Some(Self::Rook),
            'Q' => Some(Self::Queen),
            'K' => Some(Self::King),
            _ => None,
        }
    }
}

impl Square {
    #[must_use]
    pub const fn new(file: u8, rank: u8) -> Option<Self> {
        if file < 8 && rank < 8 { Some(Self { file, rank }) } else { None }
    }

    #[must_use]
    pub const fn file(self) -> u8 {
        self.file
    }

    #[must_use]
    pub const fn rank(self) -> u8 {
        self.rank
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let &[file, rank] = s.as_bytes() else {
            return None;
        };
        Self::new(file.checked_sub(b'a')?, rank.checked_sub(b'1')?)
    }
}

impl fmt::Display for Square {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}",
            char::from(b'a'.saturating_add(self.file)),
            char::from(b'1'.saturating_add(self.rank))
        )
    }
}

impl Board {
    const fn empty() -> Self {
        Self { squares: [[None; 8]; 8] }
    }

    #[must_use]
    pub fn get(&self, sq: Square) -> Option<Piece> {
        self.squares
            .get(usize::from(sq.rank))
            .and_then(|row| row.get(usize::from(sq.file)))
            .copied()
            .flatten()
    }

    pub fn pieces(&self) -> impl Iterator<Item = (Square, Piece)> + '_ {
        (0u8..8).flat_map(move |rank| {
            (0u8..8).filter_map(move |file| {
                let sq = Square { file, rank };
                self.get(sq).map(|piece| (sq, piece))
            })
        })
    }

    fn place(&mut self, sq: Square, piece: Piece) {
        if let Some(slot) = self
            .squares
            .get_mut(usize::from(sq.rank))
            .and_then(|row| row.get_mut(usize::from(sq.file)))
        {
            *slot = Some(piece);
        }
    }
}

impl UciMove {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        if !s.is_ascii() || !(4..=5).contains(&s.len()) {
            return None;
        }
        let from = Square::parse(s.get(0..2)?)?;
        let to = Square::parse(s.get(2..4)?)?;
        if from == to {
            return None;
        }
        let promotion = match s.get(4..) {
            Some("") | None => None,
            Some("q") => Some(Role::Queen),
            Some("r") => Some(Role::Rook),
            Some("b") => Some(Role::Bishop),
            Some("n") => Some(Role::Knight),
            Some(_) => return None,
        };
        Some(Self { from, to, promotion })
    }
}

impl fmt::Display for UciMove {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.from, self.to)?;
        if let Some(role) = self.promotion {
            write!(f, "{}", role.letter().to_ascii_lowercase())?;
        }
        Ok(())
    }
}

fn parse_placement(placement: &str) -> Result<Board, FenError> {
    let ranks: Vec<&str> = placement.split('/').collect();
    if ranks.len() != 8 {
        return Err(FenError::Ranks);
    }
    let mut board = Board::empty();
    for (index, text) in (0u8..8).zip(ranks) {
        let rank = 7 - index;
        let mut file: u32 = 0;
        for c in text.chars() {
            if let Some(skip) = c.to_digit(10).filter(|d| (1..=8).contains(d)) {
                file += skip;
                continue;
            }
            let role = Role::from_letter(c).ok_or(FenError::Piece(rank + 1))?;
            let color =
                if c.is_ascii_uppercase() { Color::White } else { Color::Black };
            if let Some(sq) =
                u8::try_from(file).ok().and_then(|f| Square::new(f, rank))
            {
                board.place(sq, Piece { color, role });
            }
            file += 1;
        }
        if file != 8 {
            return Err(FenError::RankWidth(rank + 1));
        }
    }
    Ok(board)
}

pub fn parse(fen: &str) -> Result<Position, FenError> {
    let fen = fen.trim();
    if fen.len() > MAX_FEN_LEN {
        return Err(FenError::TooLong);
    }
    let fields: Vec<&str> = fen.split_ascii_whitespace().collect();
    let placement = fields.first().ok_or(FenError::Ranks)?;
    if !(2..=6).contains(&fields.len()) {
        return Err(FenError::Turn);
    }
    let board = parse_placement(placement)?;
    let turn = match fields.get(1).copied() {
        Some("w") => Color::White,
        Some("b") => Color::Black,
        _ => return Err(FenError::Turn),
    };
    for color in [Color::White, Color::Black] {
        let kings = board
            .pieces()
            .filter(|(_, p)| p.color == color && p.role == Role::King)
            .count();
        if kings != 1 {
            return Err(FenError::Kings);
        }
    }
    Ok(Position { board, turn })
}
