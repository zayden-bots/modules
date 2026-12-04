use std::fmt::Write as _;

use zayden_graphics::{Canvas, RasterLimits};

use crate::fen::{Color, Position, Square, UciMove};

pub const SQUARE_PX: u32 = 64;
pub const MARGIN_PX: u32 = 28;
pub const BOARD_PX: u32 = 8 * SQUARE_PX + 2 * MARGIN_PX;

const LIGHT: &str = "#f0d9b5";
const DARK: &str = "#b58863";

pub struct BoardSvg {
    pub markup: String,
    pub canvas: Canvas,
}

#[must_use]
pub const fn raster_limits() -> RasterLimits {
    RasterLimits { max_pixels: BOARD_PX * BOARD_PX, max_dim: BOARD_PX }
}

fn origin(sq: Square, white_bottom: bool) -> (u32, u32) {
    let (file, rank) = (u32::from(sq.file()), u32::from(sq.rank()));
    let (col, row) = if white_bottom { (file, 7 - rank) } else { (7 - file, rank) };
    (MARGIN_PX + col * SQUARE_PX, MARGIN_PX + row * SQUARE_PX)
}

fn square_rect(out: &mut String, x: u32, y: u32, fill: &str, extra: &str) {
    let _ = write!(
        out,
        r#"<rect x="{x}" y="{y}" width="{SQUARE_PX}" height="{SQUARE_PX}" fill="{fill}"{extra}/>"#
    );
}

fn coordinates(out: &mut String, white_bottom: bool) {
    let half = SQUARE_PX / 2;
    for col in 0u8..8 {
        let file = if white_bottom { col } else { 7 - col };
        let x = MARGIN_PX + u32::from(col) * SQUARE_PX + half;
        let y = MARGIN_PX + 8 * SQUARE_PX + MARGIN_PX / 2 + 6;
        let _ = write!(
            out,
            r##"<text x="{x}" y="{y}" text-anchor="middle" font-size="16" fill="#e8e6e3" font-family="sans-serif">{}</text>"##,
            char::from(b'a' + file)
        );
    }
    for row in 0u8..8 {
        let rank = if white_bottom { 8 - row } else { row + 1 };
        let x = MARGIN_PX / 2;
        let y = MARGIN_PX + u32::from(row) * SQUARE_PX + half + 6;
        let _ = write!(
            out,
            r##"<text x="{x}" y="{y}" text-anchor="middle" font-size="16" fill="#e8e6e3" font-family="sans-serif">{rank}</text>"##
        );
    }
}

#[must_use]
pub fn render(position: &Position, last_move: Option<UciMove>) -> BoardSvg {
    let white_bottom = position.turn == Color::White;
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{BOARD_PX}" height="{BOARD_PX}" viewBox="0 0 {BOARD_PX} {BOARD_PX}">"#
    );
    let _ = write!(
        out,
        r##"<rect x="0" y="0" width="{BOARD_PX}" height="{BOARD_PX}" fill="#2b2a28"/>"##
    );

    for rank in 0u8..8 {
        for file in 0u8..8 {
            let Some(sq) = Square::new(file, rank) else {
                continue;
            };
            let (x, y) = origin(sq, white_bottom);
            let fill = if (file + rank) % 2 == 0 { DARK } else { LIGHT };
            square_rect(&mut out, x, y, fill, "");
        }
    }

    if let Some(mv) = last_move {
        for sq in [mv.from, mv.to] {
            let (x, y) = origin(sq, white_bottom);
            square_rect(&mut out, x, y, "#cdd26a", r#" fill-opacity="0.75""#);
        }
    }

    let half = SQUARE_PX / 2;
    for (sq, piece) in position.board.pieces() {
        let (x, y) = origin(sq, white_bottom);
        let (cx, cy) = (x + half, y + half);
        let (disc, stroke, ink) = match piece.color {
            Color::White => ("#ffffff", "#1a1a1a", "#1a1a1a"),
            Color::Black => ("#1a1a1a", "#000000", "#ffffff"),
        };
        let _ = write!(
            out,
            r#"<circle cx="{cx}" cy="{cy}" r="24" fill="{disc}" stroke="{stroke}" stroke-width="2"/>"#
        );
        let _ = write!(
            out,
            r#"<text x="{cx}" y="{}" text-anchor="middle" font-size="26" font-weight="bold" font-family="sans-serif" fill="{ink}">{}</text>"#,
            cy + 9,
            piece.role.letter()
        );
    }

    coordinates(&mut out, white_bottom);
    out.push_str("</svg>");

    BoardSvg { markup: out, canvas: Canvas { width: BOARD_PX, height: BOARD_PX } }
}
