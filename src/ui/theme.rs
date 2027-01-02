//! Design tokens (see design/), and the colors a game page takes from its logo.

use gpui_kit::{linear_color_stop, linear_gradient, rgb, rgba, Background, Hsla, Rgba};

use super::palette::{Palette, Rgb};

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn from_rgb([r, g, b]: Rgb) -> Hsla {
    color(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

/// `color-mix(in srgb, c <share>, transparent)`.
pub fn alpha(c: Hsla, share: f32) -> Hsla {
    Hsla {
        a: c.a * share,
        ..c
    }
}

/// `color-mix(in srgb, a <share>, b)` of two opaque colors.
pub fn mix(a: Hsla, b: Hsla, share: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let blend = |x: f32, y: f32| x * share + y * (1.0 - share);
    Rgba {
        r: blend(a.r, b.r),
        g: blend(a.g, b.g),
        b: blend(a.b, b.b),
        a: 1.0,
    }
    .into()
}

/// A two-color gradient, top to bottom at 180 degrees.
pub fn gradient(angle: f32, from: Hsla, to: Hsla) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(from, 0.0),
        linear_color_stop(to, 1.0),
    )
}

/// The colors in use: the launcher's own, or a game's over them.
#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: Hsla,
    pub sunken: Hsla,
    pub surface: Hsla,
    pub surface_alt: Hsla,
    pub surface_raised: Hsla,
    pub control: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub info: Hsla,
    pub success: Hsla,
    pub error: Hsla,
    pub warn: Hsla,
    /// The page background, from top to 60% and to the bottom.
    pub page_top: Hsla,
    pub page_mid: Hsla,
    pub card_top: Hsla,
    pub card_bottom: Hsla,
    /// Menus and cards of a game page; the theme's own where there is no game palette.
    pub menu: Hsla,
    pub card: Hsla,
    pub tab_bar: Hsla,
    pub group: Hsla,
    pub control_tint: Hsla,
    pub glow: Option<Rgb>,
}

impl Theme {
    pub fn new(palette: Option<Palette>) -> Theme {
        let surface = color(0x1b1f2d);
        let mut theme = Theme {
            bg: color(0x15131f),
            sunken: color(0x11101a),
            surface,
            surface_alt: color(0x181c2b),
            surface_raised: color(0x272e43),
            control: color(0x1c2230),
            border: rgba(0xffffff1a).into(),
            border_strong: rgba(0xffffff2e).into(),
            text: color(0xf3f4f8),
            muted: color(0xa2a6b8),
            accent: color(0xe2c26b),
            primary: color(0xc8302c),
            primary_hover: color(0xd9403b),
            info: color(0x5984ad),
            success: color(0x4cb782),
            error: color(0xe8625d),
            warn: color(0xd6961e),
            page_top: color(0x1d2a40),
            page_mid: color(0x171a2b),
            card_top: color(0x3a3f5c),
            card_bottom: color(0x1f2238),
            menu: surface,
            card: color(0x15131f),
            tab_bar: color(0x11101a),
            group: alpha(surface, 0.55),
            control_tint: alpha(color(0x1c2230), 0.7),
            glow: None,
        };
        if let Some(p) = palette {
            let mid = from_rgb(p.background_mid);
            let card_top = from_rgb(p.card_top);
            theme.primary = from_rgb(p.primary);
            theme.primary_hover = from_rgb(p.primary_hover);
            theme.accent = from_rgb(p.accent);
            theme.info = theme.accent;
            theme.glow = Some(p.glow);
            theme.page_top = from_rgb(p.background_top);
            theme.page_mid = mid;
            theme.card_top = card_top;
            theme.card_bottom = mid;
            theme.menu = mid;
            theme.card = mid;
            theme.tab_bar = mid;
            theme.group = alpha(card_top, 0.55);
            theme.control_tint = alpha(mid, 0.7);
        }
        theme
    }
}
