//! Colour tokens of the current interface (`src/styles/index.css`, `:root` and `:root.dark`),
//! kept as floating-point RGBA so small alphas such as 0.042 are not quantised.
//! See docs/native-rewrite/02-design-tokens.md §1.

use gpui::{point, px, BoxShadow, Hsla, Rgba};

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

const fn hex(v: u32) -> Rgba {
    rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
}

/// One `box-shadow` layer: x, y, blur, spread, colour, inset.
#[derive(Clone, Copy)]
pub struct Shadow(pub f32, pub f32, pub f32, pub f32, pub Rgba, pub bool);

pub fn shadows(layers: &[Shadow]) -> Vec<BoxShadow> {
    layers
        .iter()
        .map(|s| BoxShadow {
            color: Hsla::from(s.4),
            offset: point(px(s.0), px(s.1)),
            // GPUI's blur radius is the Gaussian's standard deviation; a CSS blur radius is
            // twice that.
            blur_radius: px(s.2 / 2.),
            spread_radius: px(s.3),
            inset: s.5,
        })
        .collect()
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub sidebar: Rgba,
    pub list_bg: Rgba,
    pub paper: Rgba,
    pub surface: Rgba,
    pub surface_elevated: Rgba,
    pub glass: Rgba,
    pub border: Rgba,
    pub border_subtle: Rgba,
    pub border_strong: Rgba,
    pub scroll_thumb: Rgba,
    pub scroll_thumb_hover: Rgba,
    pub row_active_bg: Rgba,
    pub row_active_shadow: [Shadow; 2],
    pub ink: Rgba,
    pub ink_2: Rgba,
    pub ink_3: Rgba,
    pub wash: Rgba,
    pub wash_strong: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub accent_soft: Rgba,
    pub amber: Rgba,
    pub green: Rgba,
    pub red: Rgba,
    pub shadow_sm: [Shadow; 2],
    pub modal_shadow: [Shadow; 3],
    /// `--waftmail-menu-bg` and `--waftmail-menu-shadow` (`.waftmail-dropdown-menu`).
    pub menu_bg: Rgba,
    pub menu_shadow: [Shadow; 3],
    pub liquid_bg: Rgba,
    pub liquid_border: Rgba,
    pub liquid_shadow: [Shadow; 3],
    pub liquid_hover: Rgba,
    pub keycap_bg: Rgba,
    /// Stand-in for the window's vibrancy in comparison captures (ui-snapshot.swift).
    pub backdrop: Rgba,
}

pub const LIGHT: Theme = for_platform(Theme {
    dark: false,
    sidebar: rgba(241, 243, 246, 0.72),
    list_bg: hex(0xf6f7f9),
    paper: hex(0xffffff),
    surface: hex(0xffffff),
    surface_elevated: hex(0xffffff),
    glass: rgba(255, 255, 255, 0.84),
    border: rgba(15, 18, 28, 0.068),
    border_subtle: rgba(15, 18, 28, 0.04),
    border_strong: rgba(15, 18, 28, 0.12),
    scroll_thumb: rgba(15, 18, 28, 0.2),
    scroll_thumb_hover: rgba(15, 18, 28, 0.36),
    row_active_bg: hex(0xffffff),
    row_active_shadow: [
        Shadow(0., 1., 2., 0., rgba(15, 18, 28, 0.05), false),
        Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.075), false),
    ],
    ink: hex(0x18181c),
    ink_2: hex(0x585963),
    ink_3: hex(0x8c8d96),
    wash: rgba(15, 18, 28, 0.042),
    wash_strong: rgba(15, 18, 28, 0.072),
    accent: hex(0x2563eb),
    accent_text: hex(0x1d4ed8),
    accent_soft: rgba(37, 99, 235, 0.095),
    amber: hex(0xd97706),
    green: hex(0x16a34a),
    red: hex(0xdc2626),
    menu_bg: rgba(255, 255, 255, 0.88),
    menu_shadow: [
        Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.085), false),
        Shadow(0., 16., 38., 0., rgba(15, 18, 28, 0.14), false),
        Shadow(0., 4., 12., 0., rgba(15, 18, 28, 0.06), false),
    ],
    modal_shadow: [
        Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.08), false),
        Shadow(0., 24., 64., 0., rgba(15, 18, 28, 0.18), false),
        Shadow(0., 4., 16., 0., rgba(15, 18, 28, 0.06), false),
    ],
    shadow_sm: [
        Shadow(0., 1., 2., 0., rgba(15, 18, 28, 0.04), false),
        Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.055), false),
    ],
    liquid_bg: rgba(255, 255, 255, 0.76),
    liquid_border: rgba(15, 18, 28, 0.085),
    liquid_shadow: [
        Shadow(0., 1., 0., 0., rgba(255, 255, 255, 0.9), true),
        Shadow(0., 1., 3., 0., rgba(15, 18, 28, 0.06), false),
        Shadow(0., 4., 12., 0., rgba(15, 18, 28, 0.04), false),
    ],
    liquid_hover: rgba(15, 18, 28, 0.06),
    keycap_bg: hex(0xe9ecf2),
    backdrop: hex(0xe4e6ea),
});

pub const DARK: Theme = for_platform(Theme {
    dark: true,
    sidebar: rgba(20, 21, 26, 0.62),
    list_bg: hex(0x121316),
    paper: hex(0x17181c),
    surface: hex(0x1b1d22),
    surface_elevated: hex(0x202229),
    glass: rgba(24, 26, 32, 0.80),
    border: rgba(255, 255, 255, 0.065),
    border_subtle: rgba(255, 255, 255, 0.038),
    border_strong: rgba(255, 255, 255, 0.12),
    scroll_thumb: rgba(255, 255, 255, 0.2),
    scroll_thumb_hover: rgba(255, 255, 255, 0.34),
    row_active_bg: hex(0x22242c),
    row_active_shadow: [
        Shadow(0., 1., 0., 0., rgba(255, 255, 255, 0.065), true),
        Shadow(0., 1., 2., 0., rgba(0, 0, 0, 0.32), false),
    ],
    ink: hex(0xeceef2),
    ink_2: hex(0x9a9da8),
    ink_3: hex(0x636773),
    wash: rgba(255, 255, 255, 0.05),
    wash_strong: rgba(255, 255, 255, 0.088),
    accent: hex(0x3b82f6),
    accent_text: hex(0x7cb3ff),
    accent_soft: rgba(59, 130, 246, 0.14),
    amber: hex(0xf59e0b),
    green: hex(0x34d399),
    red: hex(0xf87171),
    menu_bg: rgba(34, 36, 43, 0.88),
    menu_shadow: [
        Shadow(0., 0., 0., 0.5, rgba(255, 255, 255, 0.11), false),
        Shadow(0., 20., 44., 0., rgba(0, 0, 0, 0.56), false),
        Shadow(0., 4., 12., 0., rgba(0, 0, 0, 0.28), false),
    ],
    modal_shadow: [
        Shadow(0., 0., 0., 0.5, rgba(255, 255, 255, 0.09), false),
        Shadow(0., 24., 64., 0., rgba(0, 0, 0, 0.62), false),
        Shadow(0., 4., 16., 0., rgba(0, 0, 0, 0.28), false),
    ],
    shadow_sm: [
        Shadow(0., 1., 2., 0., rgba(0, 0, 0, 0.22), false),
        Shadow(0., 0., 0., 0.5, rgba(255, 255, 255, 0.06), true),
    ],
    liquid_bg: rgba(44, 46, 54, 0.64),
    liquid_border: rgba(255, 255, 255, 0.13),
    liquid_shadow: [
        Shadow(0., 1., 0., 0., rgba(255, 255, 255, 0.14), true),
        Shadow(0., 2., 8., 0., rgba(0, 0, 0, 0.34), false),
        Shadow(0., 1., 2., 0., rgba(0, 0, 0, 0.24), false),
    ],
    liquid_hover: rgba(255, 255, 255, 0.11),
    keycap_bg: hex(0x393d49),
    backdrop: hex(0x1e1f24),
});

/// The tokens the desktop app changes on Windows and Linux, where its window is opaque (lib.rs
/// sets `transparent = false` there) and no vibrancy shows through the sidebar
/// (index.css, `:root[data-window-platform]`). `backdrop`, the window's own colour behind
/// everything, is `--waftmail-bg` there: the app paints it on Windows and Linux (main.rs). On
/// macOS the sidebar sits on the live AppKit material.
const fn for_platform(theme: Theme) -> Theme {
    #[cfg(target_os = "windows")]
    {
        // windowsPalette.json: one surface for the window, the sidebar, the list and the paper,
        // and the active row's own colour on it.
        let surface = if theme.dark { rgba(23, 24, 28, 1.0) } else { rgba(248, 249, 251, 1.0) };
        let row_active_bg = if theme.dark { hex(0x22242c) } else { hex(0xeaf0fc) };
        Theme { sidebar: surface, list_bg: surface, paper: surface, row_active_bg, backdrop: surface, ..theme }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // "An opaque canvas keeps the sidebar readable on Linux desktops without a compositor."
        let sidebar = if theme.dark { hex(0x1d1f24) } else { hex(0xeff1f5) };
        Theme { sidebar, backdrop: theme.list_bg, ..theme }
    }
    #[cfg(target_os = "macos")]
    {
        // Keep the dark sidebar near its intended tone even above an all-white window.
        // The material still shows through, without washing out the small labels.
        if theme.dark { Theme { sidebar: Rgba { a: 0.76, ..theme.sidebar }, ..theme } } else { theme }
    }
}

impl Theme {
    /// `top` composited over `under` (source-over), opaque if `under` is.
    pub fn over(top: Rgba, under: Rgba) -> Rgba {
        let a = top.a + under.a * (1. - top.a);
        if a <= 0. {
            return Rgba { r: 0., g: 0., b: 0., a: 0. };
        }
        let mix = |t: f32, u: f32| (t * top.a + u * under.a * (1. - top.a)) / a;
        Rgba { r: mix(top.r, under.r), g: mix(top.g, under.g), b: mix(top.b, under.b), a }
    }

    /// The opaque colour of the sidebar column (its tint over the window backdrop).
    pub fn sidebar_opaque(&self) -> Rgba {
        Self::over(self.sidebar, self.backdrop)
    }

    /// Small sidebar text needs a stronger foreground on the variable AppKit material,
    /// particularly on top of the selected folder's additional wash.
    pub fn sidebar_detail(&self, selected: bool) -> Rgba {
        if !cfg!(target_os = "macos") {
            return self.ink_3;
        }
        let emphasis = if selected { 0.3 } else { 0.12 };
        Self::over(Self::alpha(self.ink, emphasis), self.ink_2)
    }

    /// Keep folder glyphs quieter than the labels, including when only icons are visible.
    pub fn sidebar_icon(&self) -> Rgba {
        if cfg!(target_os = "macos") { Self::over(Self::alpha(self.ink_2, 0.55), self.ink_3) } else { self.ink_3 }
    }

    /// `color-mix(in oklab, X N%, transparent)` = X with its alpha scaled.
    pub fn alpha(c: Rgba, factor: f32) -> Rgba {
        Rgba { a: c.a * factor, ..c }
    }
}

/// `avatarPalette.ts`: background and text colour for a sender's monogram.
pub fn avatar_tone(seed: &str, dark: bool) -> (Rgba, Rgba) {
    const TONES: [(u32, u32, (u8, u8, u8, f32), u32); 7] = [
        (0xE6F1FE, 0x0066CC, (10, 132, 255, 0.22), 0x6EB8FF),
        (0xE6F5EC, 0x15803D, (52, 211, 153, 0.2), 0x5EEAD4),
        (0xEFE9FE, 0x6D28D9, (167, 139, 250, 0.22), 0xC4B5FD),
        (0xFEF3DC, 0xB45309, (251, 191, 36, 0.2), 0xFCD34D),
        (0xFCE8EE, 0xBE185D, (244, 114, 182, 0.22), 0xF9A8D4),
        (0xE3F6F4, 0x0F766E, (45, 212, 191, 0.2), 0x5EEAD4),
        (0xE8ECFD, 0x4338CA, (129, 140, 248, 0.22), 0xA5B4FC),
    ];
    let mut hash: i32 = 0;
    for unit in seed.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(unit as i32);
    }
    let tone = TONES[((hash as i64).abs() % 7) as usize];
    if dark {
        let (r, g, b, a) = tone.2;
        (rgba(r, g, b, a), hex(tone.3))
    } else {
        (hex(tone.0), hex(tone.1))
    }
}

/// Parses `#rrggbb` (account and label colours).
pub fn parse_hex(s: &str) -> Option<Rgba> {
    let s = s.strip_prefix('#')?;
    (s.len() == 6).then(|| u32::from_str_radix(s, 16).ok().map(hex)).flatten()
}
