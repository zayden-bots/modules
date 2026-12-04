use discover::board_svg::{self, BOARD_PX};
use discover::fen::{self, UciMove};
use zayden_graphics::Canvas;

const WHITE: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const BLACK: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1";

fn first_coordinate(markup: &str) -> Option<String> {
    let texts: Vec<&str> = markup.split("<text").skip(1).collect();
    let first = texts.get(texts.len().checked_sub(16)?)?;
    let body = first.split('>').nth(1)?;
    Some(body.trim_end_matches("</text").to_owned())
}

#[test]
fn canvas_matches_markup() {
    let svg = board_svg::render(&fen::parse(WHITE).unwrap(), None);
    assert_eq!(svg.canvas, Canvas { width: 568, height: 568 });
    assert_eq!(BOARD_PX, 568);
    assert!(svg.markup.contains(r#"width="568" height="568""#));
    let limits = board_svg::raster_limits();
    assert_eq!((limits.max_pixels, limits.max_dim), (568 * 568, 568));
}

#[test]
fn element_counts() {
    let position = fen::parse(WHITE).unwrap();
    let plain = board_svg::render(&position, None);
    assert_eq!(plain.markup.matches("<rect").count(), 65);
    assert_eq!(plain.markup.matches("<circle").count(), 32);
    assert_eq!(plain.markup.matches("<text").count(), 32 + 16);

    let moved = board_svg::render(&position, UciMove::parse("e2e4"));
    assert_eq!(moved.markup.matches("<rect").count(), 67);
}

#[test]
fn orientation_follows_side_to_move() {
    let white = board_svg::render(&fen::parse(WHITE).unwrap(), None);
    assert_eq!(first_coordinate(&white.markup).as_deref(), Some("a"));
    let black = board_svg::render(&fen::parse(BLACK).unwrap(), None);
    assert_eq!(first_coordinate(&black.markup).as_deref(), Some("h"));
}
