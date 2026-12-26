//! Unified modern theme & color palette definitions for menus, dialogs, and HUD.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    Dark,
    Light,
    Sakura,
    Lavender,
    Matcha,
    Ocean,
}

impl ThemeId {
    #[allow(dead_code)]
    pub const ALL: &'static [ThemeId] = &[
        ThemeId::Dark,
        ThemeId::Light,
        ThemeId::Sakura,
        ThemeId::Lavender,
        ThemeId::Matcha,
        ThemeId::Ocean,
    ];

    #[allow(dead_code)]
    pub fn display_name(self) -> &'static str {
        match self {
            ThemeId::Dark => tr("Oscuro (Midnight)"),
            ThemeId::Light => tr("Claro (Porcelana)"),
            ThemeId::Sakura => tr("Sakura (Rosa pastel)"),
            ThemeId::Lavender => tr("Lavanda (Cyber Violet)"),
            ThemeId::Matcha => tr("Menta (Matcha)"),
            ThemeId::Ocean => tr("Océano (Azul profundo)"),
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            ThemeId::Dark => ThemePalette {
                is_dark: true,
                bg: [23, 21, 33],
                surface: [35, 31, 49],
                hover: [51, 45, 72],
                border: [68, 60, 94],
                text: [246, 242, 252],
                text_muted: [176, 168, 196],
                accent: [255, 107, 157],
                accent_hover: [255, 130, 173],
                accent_text: [255, 255, 255],
                bubble_bg: [32, 27, 44],
                bubble_border: [255, 107, 157],
                bubble_text: [248, 244, 254],
            },
            ThemeId::Light => ThemePalette {
                is_dark: false,
                bg: [250, 248, 253],
                surface: [239, 235, 246],
                hover: [227, 218, 241],
                border: [206, 197, 222],
                text: [36, 29, 48],
                text_muted: [108, 97, 128],
                accent: [217, 70, 122],
                accent_hover: [232, 88, 138],
                accent_text: [255, 255, 255],
                bubble_bg: [255, 252, 254],
                bubble_border: [110, 88, 126],
                bubble_text: [48, 34, 56],
            },
            ThemeId::Sakura => ThemePalette {
                is_dark: false,
                bg: [255, 244, 248],
                surface: [255, 230, 239],
                hover: [255, 212, 227],
                border: [242, 184, 206],
                text: [62, 30, 44],
                text_muted: [142, 88, 110],
                accent: [230, 73, 128],
                accent_hover: [242, 96, 147],
                accent_text: [255, 255, 255],
                bubble_bg: [255, 248, 251],
                bubble_border: [230, 73, 128],
                bubble_text: [64, 30, 46],
            },
            ThemeId::Lavender => ThemePalette {
                is_dark: true,
                bg: [24, 18, 38],
                surface: [37, 29, 59],
                hover: [54, 42, 86],
                border: [82, 66, 122],
                text: [244, 239, 255],
                text_muted: [182, 168, 216],
                accent: [167, 139, 250],
                accent_hover: [187, 164, 255],
                accent_text: [24, 18, 38],
                bubble_bg: [34, 26, 54],
                bubble_border: [167, 139, 250],
                bubble_text: [246, 241, 255],
            },
            ThemeId::Matcha => ThemePalette {
                is_dark: true,
                bg: [18, 29, 27],
                surface: [27, 44, 41],
                hover: [38, 62, 57],
                border: [58, 92, 84],
                text: [236, 251, 247],
                text_muted: [154, 196, 184],
                accent: [52, 211, 153],
                accent_hover: [82, 224, 172],
                accent_text: [14, 28, 24],
                bubble_bg: [24, 40, 37],
                bubble_border: [52, 211, 153],
                bubble_text: [238, 252, 248],
            },
            ThemeId::Ocean => ThemePalette {
                is_dark: true,
                bg: [15, 24, 36],
                surface: [24, 38, 58],
                hover: [35, 55, 84],
                border: [54, 82, 118],
                text: [238, 246, 255],
                text_muted: [152, 178, 210],
                accent: [56, 189, 248],
                accent_hover: [92, 206, 255],
                accent_text: [12, 24, 38],
                bubble_bg: [22, 35, 52],
                bubble_border: [56, 189, 248],
                bubble_text: [240, 248, 255],
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg: [u8; 3],
    pub surface: [u8; 3],
    pub hover: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub text_muted: [u8; 3],
    pub accent: [u8; 3],
    pub accent_hover: [u8; 3],
    pub accent_text: [u8; 3],
    pub bubble_bg: [u8; 3],
    pub bubble_border: [u8; 3],
    pub bubble_text: [u8; 3],
}

#[cfg(target_os = "windows")]
impl ThemePalette {
    /// Converts `[r, g, b]` to Win32 `COLORREF` (`0x00BBGGRR`).
    pub const fn colorref(rgb: [u8; 3]) -> u32 {
        (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
    }
}
