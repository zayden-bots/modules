#[expect(dead_code, reason = "each test file uses only part of the helpers")]
mod common;

use std::sync::Arc;

use common::{BADGES, CASINO, LEVEL, STREAK, badges, fields, progress};
use contracts::{Section, SectionInfo};
use profile::card::{AVATAR_PX, Card, EMPTY, draw, embed, ink, luminance, render};
use zayden_graphics::tiny_skia::Pixmap;
use zayden_graphics::usvg::{self, fontdb};
use zayden_graphics::{Canvas, Renderer};

const HOSTILE: &str = r#"</text><script a="b">&'"#;

type Sections = Vec<(&'static SectionInfo, Section)>;

fn full() -> Sections {
    vec![
        (&LEVEL, Section {
            progress: progress("Level 14", 1_234, 5_000).progress,
            ..fields(&[("Rank", "#12"), ("XP", "48,120")])
        }),
        (&CASINO, fields(&[("Coins", "1,204,500"), ("Gems", "17")])),
        (&STREAK, fields(&[("Current streak", "3 days")])),
        (&BADGES, badges(&[("Counting Champion", 0x00f1_c40f), ("Night owl", 0)])),
    ]
}

const fn card<'a>(
    name: &'a str,
    sections: &'a [(&'static SectionInfo, Section)],
) -> Card<'a> {
    Card { name, server: Some("The Tower"), sections }
}

macro_rules! assert_parses {
    ($drawing:expr) => {
        let tree = usvg::Tree::from_str(
            &$drawing.markup,
            &usvg::Options::default(),
            &usvg::Resolvers::default(),
        )
        .unwrap();
        let size = tree.size().to_int_size();
        assert_eq!(
            Canvas { width: size.width(), height: size.height() },
            $drawing.canvas
        );
    };
}

/// `x`, `y` and `width` of every pill.
fn pills(markup: &str) -> Vec<(f32, f32, f32)> {
    let number = |tag: &str, name: &str| {
        let rest = tag.split_once(&format!(" {name}=\""))?.1;
        rest.split_once('"')?.0.parse().ok()
    };
    markup
        .split("<rect")
        .filter(|tag| tag.contains(r#"rx="17""#))
        .filter_map(|tag| {
            Some((number(tag, "x")?, number(tag, "y")?, number(tag, "width")?))
        })
        .collect()
}

#[test]
fn every_text_is_escaped() {
    let mut sections = full();
    sections.push((&CASINO, fields(&[("Coins", HOSTILE)])));
    sections.push((&LEVEL, progress(HOSTILE, 1, 2)));
    sections.push((&BADGES, badges(&[(HOSTILE, 0x00ff_0000)])));
    let card = Card { name: HOSTILE, server: Some(HOSTILE), sections: &sections };

    let drawing = draw(&card, false);

    assert!(!drawing.markup.contains("<script"));
    assert!(drawing.markup.contains("&lt;/text&gt;"));
    assert_parses!(drawing);
}

#[test]
fn a_full_card_holds_every_section() {
    let sections = full();

    let drawing = draw(&card("Nightingale", &sections), true);

    for text in [
        "Nightingale",
        "The Tower",
        "Level 14",
        "1,234 / 5,000",
        "Casino",
        "1,204,500",
        "3 days",
        "Counting Champion",
        "Night owl",
    ] {
        assert!(drawing.markup.contains(&format!(">{text}</text>")), "{text}");
    }
    assert!(!drawing.markup.contains(EMPTY));
    assert_eq!(drawing.canvas.width, 900);
    assert_parses!(drawing);
}

#[test]
fn an_empty_card_says_so() {
    let drawing = draw(&card("Nightingale", &[]), false);

    assert!(drawing.markup.contains(">Nightingale</text>"));
    assert!(drawing.markup.contains(">N</text>"));
    assert!(drawing.markup.contains(EMPTY));
    assert_parses!(drawing);
}

#[test]
fn a_name_that_cannot_be_drawn_is_replaced() {
    let drawing = draw(&card("🎉🎉", &[]), false);

    assert!(drawing.markup.contains(">Member</text>"));
}

#[test]
fn long_names_are_cut() {
    let name = "W".repeat(60);

    let drawing = draw(&card(&name, &[]), false);

    assert!(!drawing.markup.contains(&name));
    assert!(drawing.markup.contains("W…</text>"));
}

#[test]
fn pills_wrap_without_touching() {
    let many: Vec<_> = (0..25).map(|n| format!("MAGNIFICENT BADGE {n}")).collect();
    let many: Vec<_> =
        many.iter().map(|label| (label.as_str(), 0x00f1_c40f)).collect();
    let sections = vec![(&BADGES, badges(&many))];

    let drawing = draw(&card("Nightingale", &sections), false);

    let pills = pills(&drawing.markup);
    assert_eq!(pills.len(), 25);
    for (x, y, width) in &pills {
        assert!(*x >= 40.0 && x + width <= 860.1, "{x} + {width}");
        assert!(y + 34.0 < f32::from(u16::try_from(drawing.canvas.height).unwrap()));
    }
    for pair in pills.windows(2) {
        let ((x, y, width), (next_x, next_y, _)) = (pair[0], pair[1]);
        assert!(next_y >= y + 34.0 || next_x >= x + width, "{pair:?}");
    }
    assert!(pills.last().unwrap().1 > pills.first().unwrap().1);
    assert_parses!(drawing);
}

#[test]
fn badge_text_is_readable_on_any_colour() {
    for colour in (0..0x0100_0000).step_by(4_999) {
        let paper = luminance(colour);
        let ink = if ink(colour) == "#ffffff" { 1.0 } else { 0.0 };
        let contrast = (paper.max(ink) + 0.05) / (paper.min(ink) + 0.05);
        assert!(contrast >= 4.5, "#{colour:06x}: {contrast}");
    }
}

#[test]
fn odd_progress_stays_on_the_bar() {
    for (done, of) in
        [(0, 0), (5, 0), (-3, 10), (20, 10), (i64::MAX, i64::MAX), (1, i64::MAX)]
    {
        let sections = vec![(&LEVEL, progress("Level 1", done, of))];
        let drawing = draw(&card("Nightingale", &sections), false);
        assert_parses!(drawing);
        assert!(!drawing.markup.contains(r#"width="-"#), "{done}/{of}");
    }
}

#[test]
fn the_embed_holds_the_same_content() {
    let sections = full();

    let json =
        serde_json::to_value(embed(&card("Night_ingale", &sections))).unwrap();

    assert_eq!(json["title"], "Night\\_ingale");
    let fields = json["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 4);
    assert_eq!(
        fields[0]["value"],
        "Level 14 (1,234 / 5,000)\nRank: \\#12\nXP: 48,120"
    );
    assert_eq!(fields[3]["value"], "Counting Champion, Night owl");

    let empty = serde_json::to_value(embed(&card("Nightingale", &[]))).unwrap();
    assert_eq!(empty["description"], EMPTY);
}

/// Without fonts the text is left out, so this runs the same everywhere.
#[tokio::test]
async fn cards_become_png_images() {
    let renderer = Renderer::with_fonts(
        Arc::new(fontdb::Database::new()),
        "sans-serif".to_owned(),
    );
    let sections = full();

    for (sections, avatar) in [
        (sections.as_slice(), Pixmap::new(AVATAR_PX, AVATAR_PX)),
        (sections.get(..0).unwrap(), None),
    ] {
        let card = card("Nightingale", sections);
        let canvas = draw(&card, avatar.is_some()).canvas;

        let png = render(&renderer, &card, avatar).await.unwrap();

        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(png[16..20], canvas.width.to_be_bytes());
        assert_eq!(png[20..24], canvas.height.to_be_bytes());
    }
}
