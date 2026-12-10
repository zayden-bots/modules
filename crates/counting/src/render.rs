use std::sync::OnceLock;

use latex_rust::{Dim, MathFont, SvgOptions};
use zayden_graphics::{Canvas, GraphicsError, RasterLimits, Renderer, usvg};

use crate::error::CountingError;

const FONT_SIZE_PT: i64 = 36;
const PAD_PX: u32 = 16;
const LIMITS: RasterLimits = RasterLimits { max_pixels: 4_000_000, max_dim: 4096 };

fn font() -> Option<&'static MathFont> {
    static FONT: OnceLock<Option<MathFont>> = OnceLock::new();
    FONT.get_or_init(|| MathFont::stix_two_math().ok()).as_ref()
}

fn padded(size: u32) -> Result<u32, CountingError> {
    PAD_PX
        .checked_mul(2)
        .and_then(|pad| size.checked_add(pad))
        .ok_or_else(|| CountingError::MathRender("image too large".to_owned()))
}

pub fn math_svg(latex: &str) -> Result<(String, Canvas), CountingError> {
    let font = font().ok_or_else(|| {
        CountingError::MathRender("math font unavailable".to_owned())
    })?;
    let options = SvgOptions {
        font_size_pt: Dim::from_i64(FONT_SIZE_PT),
        display: true,
        ..SvgOptions::default()
    };
    let svg = latex_rust::latex_to_svg(latex, font, &options)
        .map_err(|e| CountingError::MathRender(e.to_string()))?;
    let tree = usvg::Tree::from_str(
        &svg,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .map_err(GraphicsError::from)?;
    let size = tree.size().to_int_size();
    let body = svg
        .find("<svg")
        .and_then(|i| svg.get(i..))
        .ok_or_else(|| CountingError::MathRender("no svg root".to_owned()))?;
    let width = padded(size.width())?;
    let height = padded(size.height())?;
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\"><rect width=\"{width}\" height=\"{height}\" rx=\"12\" fill=\"#ffffff\"/><g transform=\"translate({PAD_PX} {PAD_PX})\">{body}</g></svg>"
    );
    Ok((svg, Canvas { width, height }))
}

pub async fn render_math(latex: &str) -> Result<Vec<u8>, CountingError> {
    let latex = latex.to_owned();
    let (svg, canvas) = tokio::task::spawn_blocking(move || math_svg(&latex))
        .await
        .map_err(|e| CountingError::MathRender(e.to_string()))??;
    Ok(Renderer::shared()?.render(svg, canvas, Vec::new(), LIMITS).await?)
}
