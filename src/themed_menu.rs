//! Sleek Owner-Drawn Win32 Popup Menu engine supporting live Theme Palettes
//! (Dark, Light, Sakura, Lavender, Matcha, Ocean), color preview swatches,
//! rounded accent selection pills, and clean Segoe UI typography.

use std::cell::RefCell;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse, FillRect,
    GetTextExtentPoint32W, RoundRect, SelectObject, SetBkMode, SetTextColor, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DEFAULT_QUALITY, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
    FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HFONT, OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, SetMenuInfo, HMENU, MENUINFO, MF_OWNERDRAW, MF_POPUP,
    MIM_BACKGROUND,
};

use crate::theme::ThemePalette;

#[derive(Clone)]
pub struct ThemedMenuItem {
    pub label: String,
    pub is_separator: bool,
    pub checked: bool,
    pub is_header: bool,
    pub swatch: Option<[u8; 3]>,
}

struct MenuDrawContext {
    palette: ThemePalette,
    items: Vec<ThemedMenuItem>,
    bg_brush: HBRUSH,
    font_normal: HFONT,
    font_bold: HFONT,
}

thread_local! {
    static MENU_CTX: RefCell<Option<MenuDrawContext>> = const { RefCell::new(None) };
}

pub struct ThemedMenuBuilder {
    palette: ThemePalette,
    bg_brush: HBRUSH,
}

impl ThemedMenuBuilder {
    pub unsafe fn begin(palette: ThemePalette) -> Self {
        let bg_brush = CreateSolidBrush(COLORREF(ThemePalette::colorref(palette.bg)));
        let font_normal = make_menu_font(15, false);
        let font_bold = make_menu_font(15, true);

        MENU_CTX.with(|c| {
            *c.borrow_mut() = Some(MenuDrawContext {
                palette,
                items: Vec::with_capacity(64),
                bg_brush,
                font_normal,
                font_bold,
            });
        });

        Self { palette, bg_brush }
    }

    pub unsafe fn create_submenu(&self) -> HMENU {
        let m = CreatePopupMenu().expect("CreatePopupMenu failed");
        let mi = MENUINFO {
            cbSize: std::mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: self.bg_brush,
            ..Default::default()
        };
        let _ = SetMenuInfo(m, &mi);
        m
    }

    fn push_item(item: ThemedMenuItem) -> usize {
        MENU_CTX.with(|c| {
            let mut b = c.borrow_mut();
            let ctx = b.as_mut().expect("MenuDrawContext active");
            let idx = ctx.items.len();
            ctx.items.push(item);
            idx
        })
    }

    pub unsafe fn add_item(&self, menu: HMENU, id: u32, label: &str, checked: bool) {
        let idx = Self::push_item(ThemedMenuItem {
            label: label.to_string(),
            is_separator: false,
            checked,
            is_header: false,
            swatch: None,
        });
        let _ = AppendMenuW(menu, MF_OWNERDRAW, id as usize, PCWSTR(idx as *const u16));
    }

    #[allow(dead_code)]
    pub unsafe fn add_swatch_item(
        &self,
        menu: HMENU,
        id: u32,
        label: &str,
        checked: bool,
        swatch: [u8; 3],
    ) {
        let idx = Self::push_item(ThemedMenuItem {
            label: label.to_string(),
            is_separator: false,
            checked,
            is_header: false,
            swatch: Some(swatch),
        });
        let _ = AppendMenuW(menu, MF_OWNERDRAW, id as usize, PCWSTR(idx as *const u16));
    }

    pub unsafe fn add_header(&self, menu: HMENU, id: u32, label: &str, dot: Option<[u8; 3]>) {
        let idx = Self::push_item(ThemedMenuItem {
            label: label.to_string(),
            is_separator: false,
            checked: false,
            is_header: true,
            swatch: dot,
        });
        let _ = AppendMenuW(menu, MF_OWNERDRAW, id as usize, PCWSTR(idx as *const u16));
    }

    pub unsafe fn add_submenu(&self, parent: HMENU, sub: HMENU, label: &str) {
        let idx = Self::push_item(ThemedMenuItem {
            label: label.to_string(),
            is_separator: false,
            checked: false,
            is_header: false,
            swatch: None,
        });
        let _ = AppendMenuW(
            parent,
            MF_POPUP | MF_OWNERDRAW,
            sub.0 as usize,
            PCWSTR(idx as *const u16),
        );
    }

    pub unsafe fn add_separator(&self, menu: HMENU) {
        let idx = Self::push_item(ThemedMenuItem {
            label: String::new(),
            is_separator: true,
            checked: false,
            is_header: false,
            swatch: None,
        });
        let _ = AppendMenuW(menu, MF_OWNERDRAW, 0, PCWSTR(idx as *const u16));
    }

    #[allow(dead_code)]
    pub fn palette(&self) -> ThemePalette {
        self.palette
    }
}

impl Drop for ThemedMenuBuilder {
    fn drop(&mut self) {
        MENU_CTX.with(|c| {
            if let Some(ctx) = c.borrow_mut().take() {
                unsafe {
                    if !ctx.bg_brush.0.is_null() {
                        let _ = DeleteObject(ctx.bg_brush);
                    }
                    if !ctx.font_normal.0.is_null() {
                        let _ = DeleteObject(ctx.font_normal);
                    }
                    if !ctx.font_bold.0.is_null() {
                        let _ = DeleteObject(ctx.font_bold);
                    }
                }
            }
        });
    }
}

pub unsafe fn handle_measure_item(mis: &mut MEASUREITEMSTRUCT) -> bool {
    let idx = mis.itemData;
    MENU_CTX.with(|c| {
        let binding = c.borrow();
        let Some(ctx) = binding.as_ref() else {
            return false;
        };
        let Some(item) = ctx.items.get(idx) else {
            return false;
        };
        if item.is_separator {
            mis.itemWidth = 220;
            mis.itemHeight = 9;
            return true;
        }
        let hdc = windows::Win32::Graphics::Gdi::GetDC(None);
        let old = SelectObject(
            hdc,
            if item.is_header || item.checked {
                ctx.font_bold
            } else {
                ctx.font_normal
            },
        );
        let wide: Vec<u16> = item.label.encode_utf16().collect();
        let mut sz = windows::Win32::Foundation::SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
        SelectObject(hdc, old);
        let _ = windows::Win32::Graphics::Gdi::ReleaseDC(None, hdc);

        mis.itemWidth = (sz.cx + 56).max(205) as u32;
        mis.itemHeight = 30;
        true
    })
}

pub unsafe fn handle_draw_item(dis: &DRAWITEMSTRUCT) -> bool {
    let idx = dis.itemData;
    MENU_CTX.with(|c| {
        let binding = c.borrow();
        let Some(ctx) = binding.as_ref() else {
            return false;
        };
        let Some(item) = ctx.items.get(idx) else {
            return false;
        };
        let pal = ctx.palette;
        let rc = dis.rcItem;

        // Fill base themed menu background
        let _ = FillRect(dis.hDC, &rc, ctx.bg_brush);

        if item.is_separator {
            let y = (rc.top + rc.bottom) / 2;
            let sep_rc = RECT {
                left: rc.left + 12,
                top: y,
                right: rc.right - 12,
                bottom: y + 1,
            };
            let sb = CreateSolidBrush(COLORREF(ThemePalette::colorref(pal.border)));
            let _ = FillRect(dis.hDC, &sep_rc, sb);
            let _ = DeleteObject(sb);
            return true;
        }

        let selected = (dis.itemState.0 & ODS_SELECTED.0) != 0;
        if selected {
            let hover_b = CreateSolidBrush(COLORREF(ThemePalette::colorref(pal.hover)));
            let hover_p = CreatePen(PS_SOLID, 1, COLORREF(ThemePalette::colorref(pal.hover)));
            let old_b = SelectObject(dis.hDC, hover_b);
            let old_p = SelectObject(dis.hDC, hover_p);
            let _ = RoundRect(
                dis.hDC,
                rc.left + 4,
                rc.top + 2,
                rc.right - 4,
                rc.bottom - 2,
                8,
                8,
            );
            SelectObject(dis.hDC, old_b);
            SelectObject(dis.hDC, old_p);
            let _ = DeleteObject(hover_b);
            let _ = DeleteObject(hover_p);

            // Sleek left accent pill indicator
            let pill_rc = RECT {
                left: rc.left + 6,
                top: rc.top + 7,
                right: rc.left + 9,
                bottom: rc.bottom - 7,
            };
            let ab = CreateSolidBrush(COLORREF(ThemePalette::colorref(pal.accent)));
            let _ = FillRect(dis.hDC, &pill_rc, ab);
            let _ = DeleteObject(ab);
        }

        // Left indicator: swatch dot OR active accent check dot
        let cy = (rc.top + rc.bottom) / 2;
        if let Some(sw) = item.swatch {
            let dot_b = CreateSolidBrush(COLORREF(ThemePalette::colorref(sw)));
            let dot_p = CreatePen(
                PS_SOLID,
                if item.checked { 2 } else { 1 },
                COLORREF(ThemePalette::colorref(if item.checked {
                    pal.text
                } else {
                    pal.border
                })),
            );
            let old_b = SelectObject(dis.hDC, dot_b);
            let old_p = SelectObject(dis.hDC, dot_p);
            let _ = Ellipse(dis.hDC, rc.left + 15, cy - 5, rc.left + 25, cy + 5);
            SelectObject(dis.hDC, old_b);
            SelectObject(dis.hDC, old_p);
            let _ = DeleteObject(dot_b);
            let _ = DeleteObject(dot_p);
        } else if item.checked {
            let dot_b = CreateSolidBrush(COLORREF(ThemePalette::colorref(pal.accent)));
            let dot_p = CreatePen(PS_SOLID, 1, COLORREF(ThemePalette::colorref(pal.accent)));
            let old_b = SelectObject(dis.hDC, dot_b);
            let old_p = SelectObject(dis.hDC, dot_p);
            let _ = Ellipse(dis.hDC, rc.left + 16, cy - 4, rc.left + 24, cy + 4);
            SelectObject(dis.hDC, old_b);
            SelectObject(dis.hDC, old_p);
            let _ = DeleteObject(dot_b);
            let _ = DeleteObject(dot_p);
        }

        let font = if item.is_header || item.checked {
            ctx.font_bold
        } else {
            ctx.font_normal
        };
        let old_f = SelectObject(dis.hDC, font);
        SetBkMode(dis.hDC, TRANSPARENT);
        let text_col = if item.is_header {
            pal.accent
        } else {
            pal.text
        };
        SetTextColor(dis.hDC, COLORREF(ThemePalette::colorref(text_col)));

        let mut text_rc = RECT {
            left: rc.left + 34,
            top: rc.top,
            right: rc.right - 22,
            bottom: rc.bottom,
        };
        let mut wide: Vec<u16> = item.label.encode_utf16().collect();
        let _ = DrawTextW(
            dis.hDC,
            &mut wide,
            &mut text_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(dis.hDC, old_f);
        true
    })
}

unsafe fn make_menu_font(height: i32, bold: bool) -> HFONT {
    CreateFontW(
        -height,
        0,
        0,
        0,
        if bold {
            FW_SEMIBOLD.0 as i32
        } else {
            FW_NORMAL.0 as i32
        },
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        DEFAULT_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
        w!("Segoe UI"),
    )
}
