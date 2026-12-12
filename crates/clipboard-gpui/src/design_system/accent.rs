use super::{AccentColor, Hsla, accent_rgb, color};

pub(super) struct AccentPalette {
    pub(super) primary: u32,
    pub(super) text_dark: u32,
    pub(super) hover: u32,
    pub(super) active: u32,
    subtle_light: u32,
    subtle_dark: u32,
    pub(super) ring: u32,
    pub(super) ring_light: u32,
}

impl AccentPalette {
    /// Selected history rows and their appearance preview use the same wash and stroke.
    pub(super) fn selection(&self, dark: bool) -> (Hsla, Hsla) {
        if dark {
            (color(self.subtle_dark), color(self.ring))
        } else {
            (color(self.subtle_light), color(self.ring_light))
        }
    }
}

pub(super) fn accent_palette(accent: AccentColor, dark: bool) -> AccentPalette {
    match accent {
        AccentColor::VibrantOrange => AccentPalette {
            primary: 0xc2410c,
            text_dark: 0xfdba74,
            hover: 0x9a3412,
            active: 0x7c2d12,
            subtle_light: 0xffedd5,
            subtle_dark: 0x3b1d0b,
            ring: 0xfb923c,
            ring_light: 0xcc6a00,
        },
        AccentColor::Cyan => AccentPalette {
            primary: 0x1a7770,
            text_dark: 0x9bc8c3,
            hover: 0x17625c,
            active: 0x18524e,
            subtle_light: 0xe3f0ee,
            subtle_dark: 0x1c3330,
            ring: 0x6d9591,
            ring_light: 0x698986,
        },
        AccentColor::Rouge => AccentPalette {
            primary: 0x9d2933,
            text_dark: 0xe6b7b5,
            hover: 0x8d1726,
            active: 0x741721,
            subtle_light: 0xfee4e3,
            subtle_dark: 0x4d2525,
            ring: 0xea9796,
            ring_light: 0xb96a6a,
        },
        AccentColor::GoogleBlue => AccentPalette {
            primary: 0x185abc,
            text_dark: 0x8ab4f8,
            hover: 0x164e96,
            active: 0x143e78,
            subtle_light: 0xe8f0fe,
            subtle_dark: 0x1b2a4a,
            ring: 0x8ab4f8,
            ring_light: 0x5d85c6,
        },
        AccentColor::Custom([r, g, b]) => {
            custom_palette(color(u32::from_be_bytes([0, r, g, b])), dark)
        }
    }
}

pub(super) fn luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

/// The primary token doubles as small text on tinted surfaces. Adjust only
/// lightness, leaving headroom for the hover/press steps even at black or white.
fn control_fill(mut picked: Hsla, dark: bool) -> Hsla {
    let lum = luminance(picked);
    let target = if dark {
        lum.clamp(0.48, 0.80)
    } else {
        lum.clamp(0.03, 0.11)
    };
    if target == lum {
        return picked;
    }
    // With hue and saturation held fixed, luminance increases monotonically.
    let (mut low, mut high) = (0., 1.);
    for _ in 0..10 {
        picked.l = (low + high) * 0.5;
        if luminance(picked) < target {
            low = picked.l;
        } else {
            high = picked.l;
        }
    }
    picked
}

fn custom_palette(picked: Hsla, dark: bool) -> AccentPalette {
    let fill = control_fill(picked, dark);
    let [r, g, b] = accent_rgb(fill);
    let primary = u32::from_be_bytes([0, r, g, b]);
    let mix = |base: u8, weight: f32| {
        let channel =
            |v: u8| (f32::from(base) * (1. - weight) + f32::from(v) * weight).round() as u8;
        u32::from_be_bytes([0, channel(r), channel(g), channel(b)])
    };
    let ink = if dark { 255 } else { 0 };
    AccentPalette {
        primary,
        text_dark: primary,
        hover: mix(ink, 0.82),
        active: mix(ink, 0.66),
        subtle_light: mix(255, 0.10),
        subtle_dark: mix(24, 0.14),
        ring: primary,
        ring_light: primary,
    }
}
