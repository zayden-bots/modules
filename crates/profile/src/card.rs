use std::fmt::Write as _;

use contracts::profile::{Badge, Field, Progress};
use contracts::{Section, SectionInfo};
use serenity::all::CreateEmbed;
use zayden_core::limits::embed::FIELD_VALUE;
use zayden_core::text::{escape_markdown, truncate};
use zayden_core::{FormatNum as _, display_safe};
use zayden_graphics::text::{clean, escape_xml, fit, width};
use zayden_graphics::tiny_skia::Pixmap;
use zayden_graphics::{Canvas, GraphicsError, Overlay, RasterLimits, Renderer};

pub const AVATAR_PX: u32 = 112;
pub const EMPTY: &str = "Nothing to show yet";

const WIDTH: u32 = 900;
const LIMITS: RasterLimits =
    RasterLimits { max_pixels: WIDTH * 4_000, max_dim: 4_000 };
const NO_NAME: &str = "Member";
const MAX_CHARS: usize = 64;

/// Capitals in Noto Sans run about this much wider than `text::width` says.
const SLACK: f32 = 1.24;

const LEFT: f32 = 40.0;
const RIGHT: f32 = 860.0;
const BODY: f32 = RIGHT - LEFT;
const TOP: u32 = 40;
const GAP: u32 = 24;

const NAME_X: f32 = 180.0;
const NAME_SIZE: f32 = 38.0;
const SERVER_SIZE: f32 = 20.0;

const BAR_H: u32 = 16;
const BAR_TOP: u32 = 32;

const TILE_GAP: f32 = 16.0;
const TILE_W: f32 = (BODY - TILE_GAP) / 2.0;
const TILE_PAD: f32 = 20.0;
const TILE_HEAD: u32 = 46;
const TILE_FOOT: u32 = 14;
const TILE_ROW_GAP: u32 = 16;
const ROW_H: u32 = 30;

const PILL_H: u32 = 34;
const PILL_PAD: f32 = 16.0;
const PILL_GAP: f32 = 10.0;
const PILL_ROW: u32 = 44;
const PILL_TOP: u32 = 28;

const TITLE_SIZE: f32 = 16.0;
const TEXT_SIZE: f32 = 18.0;

const COLOUR_BG: &str = "#2b2d31";
const COLOUR_TILE: &str = "#383a40";
const COLOUR_CHIP: &str = "#1e1f22";
const COLOUR_ACCENT: &str = "#5865f2";
const COLOUR_TEXT: &str = "#f2f3f5";
const COLOUR_MUTED: &str = "#b5bac1";
const COLOUR_EDGE: &str = "#6d6f78";

#[derive(Debug, Clone, Copy)]
pub struct Card<'a> {
    pub name: &'a str,
    pub server: Option<&'a str>,
    pub sections: &'a [(&'static SectionInfo, Section)],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    pub markup: String,
    pub canvas: Canvas,
}

/// Without a picture the avatar's place holds the name's first letter.
#[must_use]
pub fn draw(card: &Card<'_>, has_avatar: bool) -> Drawing {
    let mut body = String::with_capacity(8 * 1024);
    header(&mut body, card, has_avatar);

    let mut y = TOP + AVATAR_PX + GAP;
    if card.sections.is_empty() {
        y = empty(&mut body, y);
    }
    for (_, section) in card.sections {
        if let Some(progress) = &section.progress {
            y = bar(&mut body, y, progress);
        }
    }
    y = tiles(&mut body, y, card.sections);
    for (info, section) in card.sections {
        if !section.badges.is_empty() {
            y = pills(&mut body, y, info.feature.label, &section.badges);
        }
    }

    let height = y + TOP - GAP;
    let markup = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}"><rect width="{WIDTH}" height="{height}" fill="{COLOUR_BG}"/>{body}</svg>"#
    );
    Drawing { markup, canvas: Canvas { width: WIDTH, height } }
}

pub async fn render(
    renderer: &Renderer,
    card: &Card<'_>,
    avatar: Option<Pixmap>,
) -> Result<Vec<u8>, GraphicsError> {
    let Drawing { markup, canvas } = draw(card, avatar.is_some());
    let overlays =
        avatar.map(|pixmap| Overlay { pixmap, x: 40, y: 40 }).into_iter().collect();
    renderer.render(markup, canvas, overlays, LIMITS).await
}

/// The same content as the picture, for when it can't be drawn.
pub fn embed(card: &Card<'_>) -> CreateEmbed<'static> {
    let mut embed = CreateEmbed::new().title(display_safe(card.name));
    if card.sections.is_empty() {
        return embed.description(EMPTY);
    }

    for (info, section) in card.sections {
        let progress = section.progress.iter().map(|progress| {
            format!("{} ({})", escape_markdown(&progress.label), steps(progress))
        });
        let fields = section.fields.iter().map(|field| {
            format!("{}: {}", field.label, escape_markdown(&field.value))
        });
        let badges: Vec<_> = section
            .badges
            .iter()
            .map(|badge| escape_markdown(&badge.label))
            .collect();
        let badges = (!badges.is_empty()).then(|| badges.join(", "));

        let lines: Vec<_> = progress.chain(fields).chain(badges).collect();
        embed = embed.field(
            info.feature.label,
            truncate(&lines.join("\n"), FIELD_VALUE, "…"),
            true,
        );
    }
    embed
}

/// Black or white, whichever reads better on the colour.
#[must_use]
pub fn ink(colour: u32) -> &'static str {
    // Where the contrast with black and with white is the same.
    if luminance(colour) > 0.179 { "#000000" } else { "#ffffff" }
}

/// Relative luminance as defined by WCAG 2.
#[must_use]
pub fn luminance(colour: u32) -> f32 {
    let [_, red, green, blue] = colour.to_be_bytes();
    let [red, green, blue] = [red, green, blue].map(|channel| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.0722f32.mul_add(blue, 0.2126f32.mul_add(red, 0.7152 * green))
}

fn measure(text: &str, size: f32) -> f32 {
    width(text, size) * SLACK
}

fn cut(raw: &str, size: f32, room: f32) -> String {
    fit(&clean(raw, MAX_CHARS).unwrap_or_default(), size, room / SLACK)
}

struct Text<'a> {
    x: f32,
    y: u32,
    size: f32,
    fill: &'a str,
    anchor: &'a str,
}

impl Text<'_> {
    fn write(&self, out: &mut String, text: &str) {
        let Self { x, y, size, fill, anchor } = self;
        let _ = write!(
            out,
            r#"<text x="{x:.1}" y="{y}" font-family="sans-serif" font-size="{size}" fill="{fill}" text-anchor="{anchor}">{}</text>"#,
            escape_xml(text),
        );
    }
}

fn header(out: &mut String, card: &Card<'_>, has_avatar: bool) {
    let name = clean(card.name, MAX_CHARS).unwrap_or_else(|| NO_NAME.to_owned());

    let _ = write!(out, r#"<circle cx="96" cy="96" r="56" fill="{COLOUR_CHIP}"/>"#);
    if !has_avatar {
        let initial: String =
            name.chars().take(1).flat_map(char::to_uppercase).collect();
        Text { x: 96.0, y: 114, size: 50.0, fill: COLOUR_MUTED, anchor: "middle" }
            .write(out, &initial);
    }

    let server = card.server.and_then(|server| clean(server, MAX_CHARS));
    let room = RIGHT - NAME_X;
    Text {
        x: NAME_X,
        y: if server.is_some() { 94 } else { 109 },
        size: NAME_SIZE,
        fill: COLOUR_TEXT,
        anchor: "start",
    }
    .write(out, &cut(&name, NAME_SIZE, room));
    if let Some(server) = server {
        Text {
            x: NAME_X,
            y: 126,
            size: SERVER_SIZE,
            fill: COLOUR_MUTED,
            anchor: "start",
        }
        .write(out, &cut(&server, SERVER_SIZE, room));
    }
}

fn empty(out: &mut String, y: u32) -> u32 {
    const HEIGHT: u32 = 96;
    panel(out, LEFT, y, BODY, HEIGHT);
    Text {
        x: LEFT + BODY / 2.0,
        y: y + 55,
        size: 22.0,
        fill: COLOUR_MUTED,
        anchor: "middle",
    }
    .write(out, EMPTY);
    y + HEIGHT + GAP
}

fn panel(out: &mut String, x: f32, y: u32, width: f32, height: u32) {
    let _ = write!(
        out,
        r#"<rect x="{x:.1}" y="{y}" width="{width:.1}" height="{height}" rx="12" fill="{COLOUR_TILE}"/>"#
    );
}

fn steps(progress: &Progress) -> String {
    format!("{} / {}", progress.done.format(), progress.of.format())
}

/// From 0 to 1, without trusting the numbers.
fn share(progress: &Progress) -> f32 {
    if progress.of <= 0 {
        return 0.0;
    }
    let done = i128::from(progress.done.clamp(0, progress.of));
    let thousandths = done * 1_000 / i128::from(progress.of);
    f32::from(u16::try_from(thousandths).unwrap_or_default()) / 1_000.0
}

fn bar(out: &mut String, y: u32, progress: &Progress) -> u32 {
    let steps = steps(progress);
    let steps = cut(&steps, TEXT_SIZE, BODY / 2.0);
    let room = BODY - measure(&steps, TEXT_SIZE) - TILE_GAP;
    Text { x: LEFT, y: y + 18, size: 22.0, fill: COLOUR_TEXT, anchor: "start" }
        .write(out, &cut(&progress.label, 22.0, room));
    Text { x: RIGHT, y: y + 18, size: TEXT_SIZE, fill: COLOUR_MUTED, anchor: "end" }
        .write(out, &steps);

    let top = y + BAR_TOP;
    let _ = write!(
        out,
        r#"<rect x="{LEFT}" y="{top}" width="{BODY}" height="{BAR_H}" rx="8" fill="{COLOUR_CHIP}"/>"#
    );
    let share = share(progress);
    if share > 0.0 {
        // Narrower than its height, the rounded end would be squashed.
        let done = (BODY * share).max(16.0);
        let _ = write!(
            out,
            r#"<rect x="{LEFT}" y="{top}" width="{done:.1}" height="{BAR_H}" rx="8" fill="{COLOUR_ACCENT}"/>"#
        );
    }
    top + BAR_H + GAP
}

fn tiles(
    out: &mut String,
    mut y: u32,
    sections: &[(&'static SectionInfo, Section)],
) -> u32 {
    let tiles: Vec<_> =
        sections.iter().filter(|(_, section)| !section.fields.is_empty()).collect();
    if tiles.is_empty() {
        return y;
    }

    for pair in tiles.chunks(2) {
        let rows = pair.iter().map(|(_, section)| section.fields.len()).max();
        let rows = u32::try_from(rows.unwrap_or_default()).unwrap_or(u32::MAX);
        let height =
            rows.saturating_mul(ROW_H).saturating_add(TILE_HEAD + TILE_FOOT);
        for ((info, section), x) in pair.iter().zip([LEFT, LEFT + TILE_W + TILE_GAP])
        {
            panel(out, x, y, TILE_W, height);
            tile(out, x, y, info.feature.label, &section.fields);
        }
        y = y.saturating_add(height + TILE_ROW_GAP);
    }
    y - TILE_ROW_GAP + GAP
}

fn tile(out: &mut String, x: f32, y: u32, label: &str, fields: &[Field]) {
    let room = TILE_PAD.mul_add(-2.0, TILE_W);
    Text {
        x: x + TILE_PAD,
        y: y + 30,
        size: TITLE_SIZE,
        fill: COLOUR_MUTED,
        anchor: "start",
    }
    .write(out, &cut(label, TITLE_SIZE, room));

    let rows = (0..).map(|row| y + TILE_HEAD + 20 + row * ROW_H);
    for (field, line) in fields.iter().zip(rows) {
        let name = cut(field.label, TEXT_SIZE, room / 2.0);
        let left = room - measure(&name, TEXT_SIZE) - TILE_GAP;
        Text {
            x: x + TILE_PAD,
            y: line,
            size: TEXT_SIZE,
            fill: COLOUR_MUTED,
            anchor: "start",
        }
        .write(out, &name);
        Text {
            x: x + TILE_W - TILE_PAD,
            y: line,
            size: TEXT_SIZE,
            fill: COLOUR_TEXT,
            anchor: "end",
        }
        .write(out, &cut(&field.value, TEXT_SIZE, left));
    }
}

fn pills(out: &mut String, y: u32, label: &str, badges: &[Badge]) -> u32 {
    Text {
        x: LEFT,
        y: y + 16,
        size: TITLE_SIZE,
        fill: COLOUR_MUTED,
        anchor: "start",
    }
    .write(out, &cut(label, TITLE_SIZE, BODY));

    let mut x = LEFT;
    let mut top = y + PILL_TOP;
    for badge in badges {
        let text = cut(&badge.label, TITLE_SIZE, PILL_PAD.mul_add(-2.0, BODY));
        if text.is_empty() {
            continue;
        }
        let width = PILL_PAD.mul_add(2.0, measure(&text, TITLE_SIZE));
        if x > LEFT && x + width > RIGHT {
            x = LEFT;
            top += PILL_ROW;
        }

        let [_, red, green, blue] = badge.colour.to_be_bytes();
        // The outline keeps a pill visible when it has the background's colour.
        let _ = write!(
            out,
            r##"<rect x="{x:.1}" y="{top}" width="{width:.1}" height="{PILL_H}" rx="17" fill="#{red:02x}{green:02x}{blue:02x}" stroke="{COLOUR_EDGE}"/>"##
        );
        Text {
            x: x + width / 2.0,
            y: top + 23,
            size: TITLE_SIZE,
            fill: ink(badge.colour),
            anchor: "middle",
        }
        .write(out, &text);
        x += width + PILL_GAP;
    }
    top + PILL_H + GAP
}
