//! Images GPUI doesn't make for us: logos resampled to the size they are drawn at (GPUI scales
//! a texture without mipmaps, which shows as jagged edges), and the radial glow behind a game
//! page (GPUI has no radial gradient).

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::RenderImage;
use image::imageops::FilterType;
use image::{Frame, RgbaImage};

use super::assets;
use super::palette::{self, Palette, Rgb};

/// What a logo gives the screens.
#[derive(Clone, Copy)]
pub struct LogoInfo {
    /// Width over height.
    pub aspect: f32,
    /// Where the lettering's baseline falls, from the top (0 to 1).
    pub baseline: f32,
    pub palette: Option<Palette>,
}

struct Logo {
    /// Premultiplied, so that resampling doesn't darken the edges.
    pixels: RgbaImage,
    info: LogoInfo,
}

#[derive(Default)]
pub struct Images {
    logos: HashMap<String, Option<Logo>>,
    scaled: HashMap<(String, u32), Arc<RenderImage>>,
    glows: HashMap<Rgb, Arc<RenderImage>>,
}

fn premultiply(image: &mut RgbaImage) {
    for p in image.pixels_mut() {
        let a = u16::from(p[3]);
        for c in 0..3 {
            p[c] = ((u16::from(p[c]) * a + 127) / 255) as u8;
        }
    }
}

fn unpremultiply(image: &mut RgbaImage) {
    for p in image.pixels_mut() {
        let a = u16::from(p[3]);
        for c in 0..3 {
            // A fully transparent pixel stays as it is.
            if let Some(v) = (u16::from(p[c]) * 255 + a / 2).checked_div(a) {
                p[c] = v.min(255) as u8;
            }
        }
    }
}

/// Back to straight alpha, in the BGRA order GPUI uploads.
fn to_render_image(mut image: RgbaImage) -> Arc<RenderImage> {
    unpremultiply(&mut image);
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

/// A copy `width` pixels wide that samples four source pixels per pixel, without averaging the
/// rest: the logos' palettes and baselines were chosen from copies made this way, and averaging
/// would mix a logo's color with its outline.
fn sampled_to_width(image: &RgbaImage, width: u32) -> RgbaImage {
    let height = ((width as f32 * image.height() as f32 / image.width().max(1) as f32).round()
        as u32)
        .max(1);
    RgbaImage::from_fn(width, height, |x, y| {
        let sx = (x as f32 + 0.5) * image.width() as f32 / width as f32 - 0.5;
        let sy = (y as f32 + 0.5) * image.height() as f32 / height as f32 - 0.5;
        image::imageops::sample_bilinear(
            image,
            (sx / (image.width() - 1).max(1) as f32).clamp(0., 1.),
            (sy / (image.height() - 1).max(1) as f32).clamp(0., 1.),
        )
        .unwrap_or(image::Rgba([0; 4]))
    })
}

fn read(key: &str) -> Option<Logo> {
    let mut pixels = image::load_from_memory(assets::logo(key)?)
        .ok()?
        .into_rgba8();
    premultiply(&mut pixels);
    // The palette and the baseline are read from small copies. Resampled premultiplied, so the
    // color under transparent pixels doesn't leak into the logo's hues.
    let mut small = sampled_to_width(&pixels, 96);
    unpremultiply(&mut small);
    let medium = sampled_to_width(&pixels, 256);
    let info = LogoInfo {
        aspect: pixels.width() as f32 / pixels.height().max(1) as f32,
        baseline: palette::baseline(
            medium.as_raw(),
            medium.width() as usize,
            medium.height() as usize,
        ),
        palette: palette::from_pixels(small.as_raw()),
    };
    Some(Logo { pixels, info })
}

impl Images {
    fn logo_entry(&mut self, game_name: &str) -> (String, Option<&Logo>) {
        let key = assets::logo_key(game_name);
        let logo = self.logos.entry(key.clone()).or_insert_with(|| read(&key));
        (key, logo.as_ref())
    }

    pub fn info(&mut self, game_name: &str) -> Option<LogoInfo> {
        self.logo_entry(game_name).1.map(|l| l.info)
    }

    /// The game's logo, `height` device pixels tall.
    pub fn logo(&mut self, game_name: &str, height: u32) -> Option<Arc<RenderImage>> {
        let height = height.max(1);
        let key = assets::logo_key(game_name);
        if let Some(found) = self.scaled.get(&(key.clone(), height)) {
            return Some(found.clone());
        }
        let (key, logo) = self.logo_entry(game_name);
        let logo = logo?;
        let width = ((height as f32 * logo.info.aspect).round() as u32).max(1);
        let image = to_render_image(image::imageops::resize(
            &logo.pixels,
            width,
            height,
            FilterType::Lanczos3,
        ));
        self.scaled.insert((key, height), image.clone());
        Some(image)
    }

    /// The top-right quarter of an ellipse of `color`, 28% opaque at its center and gone at its
    /// edge; drawn stretched to 720 x 420.
    pub fn glow(&mut self, color: Rgb) -> Arc<RenderImage> {
        self.glows
            .entry(color)
            .or_insert_with(|| {
                let (width, height) = (360u32, 210u32);
                let image = RgbaImage::from_fn(width, height, |x, y| {
                    let dx = (width - x) as f32 / width as f32;
                    let dy = y as f32 / height as f32;
                    let falloff = (1.0 - (dx * dx + dy * dy).sqrt()).max(0.0);
                    // Ordered dithering hides the bands of a faint 8-bit ramp.
                    let dither = ((x % 2) * 2 + (y % 2) * 3) % 4;
                    let alpha = 0.28 * 255.0 * falloff + dither as f32 / 4.0;
                    image::Rgba([color[2], color[1], color[0], alpha as u8])
                });
                Arc::new(RenderImage::new(vec![Frame::new(image)]))
            })
            .clone()
    }
}
