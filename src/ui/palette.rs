//! What a game page takes from its logo: its colors and where its lettering's baseline falls.

/// `0xRRGGBB`.
pub type Rgb = [u8; 3];

/// Colors a game page takes from its logo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Buttons: dark enough for light text.
    pub primary: Rgb,
    pub primary_hover: Rgb,
    /// Highlights, progress and links: light enough for the dark background.
    pub accent: Rgb,
    /// The hue of the faint wash behind the page header.
    pub glow: Rgb,
    /// The page background fades from `background_top` through `background_mid` to the theme's own.
    pub background_top: Rgb,
    pub background_mid: Rgb,
    /// Start of the highlighted card's gradient: a lighter shade that still carries small text.
    pub card_top: Rgb,
}

const BINS: usize = 24;
/// Text on the primary button is the theme's near-white.
const LIGHT_TEXT: Rgb = [243, 244, 248];
const MIN_CONTRAST: f64 = 4.5;
/// Secondary text must stay readable on every background of a palette.
const MUTED_TEXT: Rgb = [162, 166, 184];
/// A little above WCAG AA's 4.5:1 so rounding to 8-bit colors can't drop below it.
const READABLE: f64 = 4.6;

fn to_hsl([r, g, b]: Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r, g, b].map(|v| ((v + m) * 255.0).round() as u8)
}

/// Moves the lightness from `l` by `step` until `ok` holds, stopping before black or white.
fn adjust_until(h: f64, s: f64, mut l: f64, step: f64, ok: impl Fn(Rgb) -> bool) -> Rgb {
    let mut color = from_hsl(h, s, l);
    while !ok(color) && l + step > 0.08 && l + step < 0.95 {
        l += step;
        color = from_hsl(h, s, l);
    }
    color
}

fn luminance(color: Rgb) -> f64 {
    let [r, g, b] = color.map(|v| {
        let c = f64::from(v) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Pixels counted as "colorful": a logo that has none of the strict kind is read again with the
/// relaxed one.
const STRICT: (f64, f64) = (0.15, 0.15);
const RELAXED: (f64, f64) = (0.05, 0.12);

/// The dominant hue of the pixels at least as colorful as `limits` (saturation, lightness), as the
/// average color of its bin.
fn dominant_color(rgba: &[u8], (saturation, lightness): (f64, f64)) -> Option<Rgb> {
    let mut weight = [0.0f64; BINS];
    let mut sum = [[0.0f64; 3]; BINS];
    let mut count = [0usize; BINS];
    let mut opaque = 0usize;

    for pixel in rgba.as_chunks::<4>().0 {
        if pixel[3] < 128 {
            continue;
        }
        opaque += 1;
        let rgb = [pixel[0], pixel[1], pixel[2]];
        let (h, s, l) = to_hsl(rgb);
        if s < saturation || l < lightness || l > 0.92 {
            continue;
        }
        let w = s * (1.0 - (2.0 * l - 1.0).abs());
        let bin = (((h / 360.0) * BINS as f64) as usize).min(BINS - 1);
        weight[bin] += w;
        count[bin] += 1;
        for k in 0..3 {
            sum[bin][k] += f64::from(rgb[k]) * w;
        }
    }
    if opaque == 0 {
        return None;
    }

    // A hue spreads over neighbouring bins (red wraps around), so score with the neighbours.
    let around = |i: usize| ((i + BINS - 1) % BINS, (i + 1) % BINS);
    let score = |i: usize| {
        let (before, after) = around(i);
        weight[i] + 0.5 * (weight[before] + weight[after])
    };
    let best = (1..BINS).fold(0, |best, i| if score(i) > score(best) { i } else { best });
    // Colorful pixels around the winning hue must be a real share of the logo, not a few specks.
    let (before, after) = around(best);
    let share = count[best] + count[before] + count[after];
    if weight[best] == 0.0 || (share as f64) < opaque as f64 * 0.05 {
        return None;
    }
    Some(sum[best].map(|v| (v / weight[best]).round() as u8))
}

/// The dominant hue of an image (RGBA bytes), turned into a palette that stays readable on the
/// launcher's dark theme. Transparent, near-white, near-black and grey pixels are ignored; a logo
/// made of muted tints (silver, slate) takes the hue of those. `None` when it has no hue at all
/// (the default theme then stays).
pub fn from_pixels(rgba: &[u8]) -> Option<Palette> {
    let base = dominant_color(rgba, STRICT).or_else(|| dominant_color(rgba, RELAXED))?;
    let (h, s0, _) = to_hsl(base);
    let s = s0.clamp(0.45, 0.8);

    let light_text = |c: Rgb| contrast(c, LIGHT_TEXT) >= MIN_CONTRAST;
    let muted_readable = |c: Rgb| contrast(MUTED_TEXT, c) >= READABLE;
    let s_top = s0.clamp(0.4, 0.6);
    // Backgrounds are only ever darkened from these lightest shades, so an accent that reads on
    // the lightest one reads on all of them.
    let lightest_card = from_hsl(h, s_top, 0.26);
    Some(Palette {
        primary: adjust_until(h, s, 0.45, -0.01, light_text),
        primary_hover: adjust_until(h, s, 0.51, -0.01, light_text),
        accent: adjust_until(h, s0.clamp(0.5, 0.85), 0.68, 0.01, |c| {
            contrast(c, lightest_card) >= READABLE
        }),
        glow: base,
        background_top: adjust_until(h, s_top, 0.2, -0.01, muted_readable),
        background_mid: adjust_until(h, s0.clamp(0.3, 0.45), 0.13, -0.01, muted_readable),
        card_top: adjust_until(h, s_top, 0.26, -0.01, muted_readable),
    })
}

/// A pixel counts as part of the lettering from this opacity.
const OPAQUE: u8 = 128;

/// Where the baseline of a logo made of letters falls, from the top of the image (0 to 1). Most
/// letters end on the baseline and a few (y, p, g, q, j) hang under it, so the baseline is where
/// most columns of the lettering end; what goes lower is a descender. 1 for an empty image.
pub fn baseline(rgba: &[u8], width: usize, height: usize) -> f32 {
    // The last opaque row of each column that has any.
    let bottoms: Vec<usize> = (0..width)
        .filter_map(|x| {
            (0..height)
                .rev()
                .find(|y| rgba[(y * width + x) * 4 + 3] >= OPAQUE)
        })
        .collect();
    if bottoms.is_empty() {
        return 1.0;
    }
    // Group the columns by where they end (bins of about 3% of the height); the fullest bin, and
    // the lower one when two tie, is the baseline's.
    let bin = ((height as f32 * 0.03).round() as usize).max(1);
    let mut counts = std::collections::BTreeMap::<usize, usize>::new();
    for bottom in &bottoms {
        *counts.entry(bottom / bin).or_default() += 1;
    }
    let (best, _) = counts
        .into_iter()
        .max_by_key(|&(key, count)| (count, key))
        .expect("at least one column");
    let lowest = bottoms
        .iter()
        .filter(|&&b| b / bin == best)
        .max()
        .expect("the bin has columns");
    (lowest + 1) as f32 / height as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(colors: &[(Rgb, u8, usize)]) -> Vec<u8> {
        colors
            .iter()
            .flat_map(|&([r, g, b], a, n)| [r, g, b, a].repeat(n))
            .collect()
    }

    #[test]
    fn a_palette_follows_the_dominant_hue_and_stays_readable() {
        let data = pixels(&[
            ([20, 80, 220], 255, 60),
            ([220, 40, 40], 255, 10),
            ([255, 255, 255], 255, 30),
        ]);
        let palette = from_pixels(&data).unwrap();
        assert!(palette.accent[2] > palette.accent[0], "{palette:?}");
        assert!(contrast(palette.primary, LIGHT_TEXT) >= MIN_CONTRAST);
        assert!(contrast(palette.primary_hover, LIGHT_TEXT) >= MIN_CONTRAST);
        for background in [
            palette.background_top,
            palette.background_mid,
            palette.card_top,
        ] {
            assert!(contrast(MUTED_TEXT, background) >= MIN_CONTRAST);
            assert!(contrast(palette.accent, background) >= MIN_CONTRAST);
        }
    }

    #[test]
    fn a_logo_without_any_hue_keeps_the_default_theme() {
        assert_eq!(from_pixels(&pixels(&[([128, 128, 128], 255, 100)])), None);
        assert_eq!(from_pixels(&pixels(&[([255, 0, 0], 0, 100)])), None);
        assert_eq!(from_pixels(&[]), None);
    }

    #[test]
    fn a_muted_logo_takes_the_hue_of_its_tints() {
        // Slate: under the strict saturation limit, over the relaxed one.
        let data = pixels(&[([120, 126, 138], 255, 100)]);
        assert!(from_pixels(&data).is_some());
    }

    #[test]
    fn descenders_hang_under_the_baseline() {
        // 10 columns end at row 59 of 100, 2 (a "y") go down to row 99.
        let (width, height) = (12, 100);
        let mut data = vec![0u8; width * height * 4];
        for x in 0..width {
            let end = if x < 10 { 60 } else { 100 };
            for y in 20..end {
                data[(y * width + x) * 4 + 3] = 255;
            }
        }
        assert_eq!(baseline(&data, width, height), 0.6);
        assert_eq!(baseline(&vec![0; 400], 10, 10), 1.0);
    }
}
