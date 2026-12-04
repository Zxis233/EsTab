use super::widgets::{
    APP, DEFAULT, DETAIL, FEEDBACK, FILE, KEY, PEER, PIN, PORT, SAVE, STATE, TOGGLE, control_text,
    scaled, wide,
};
use std::{mem::size_of_val, ptr::null, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{COLORREF, HWND, LRESULT, RECT},
    Graphics::{
        Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
            DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
        },
        Gdi::{
            BLACK_BRUSH, CreateSolidBrush, DC_BRUSH, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX,
            DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, FillRect, FrameRect,
            GetStockObject, HBRUSH, HDC, OPAQUE, RestoreDC, SaveDC, SelectObject, SetBkColor,
            SetBkMode, SetDCBrushColor, SetTextColor, TRANSPARENT,
        },
    },
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    UI::{
        Controls::{
            CDDS_PREPAINT, CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT,
            CDRF_SKIPDEFAULT, COMBOBOXINFO, DRAWITEMSTRUCT, GetComboBoxInfo, NMCUSTOMDRAW,
            ODS_COMBOBOXEDIT, ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
            SetWindowTheme,
        },
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            CB_GETLBTEXT, CB_GETLBTEXTLEN, GetClientRect, GetDlgCtrlID, SendMessageW,
            WM_CTLCOLORSTATIC, WM_GETFONT,
        },
    },
};

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const BACKGROUND: COLORREF = rgb(23, 25, 30);
const FIELD: COLORREF = rgb(32, 36, 44);
const BORDER: COLORREF = rgb(67, 75, 88);
const TEXT: COLORREF = rgb(226, 231, 239);
const SECONDARY: COLORREF = rgb(175, 185, 200);
const DISABLED: COLORREF = rgb(119, 131, 148);
const ACCENT: COLORREF = rgb(143, 185, 243);
const COMBO_SELECTION: COLORREF = rgb(35, 67, 110);

struct Brush(HBRUSH);

impl Brush {
    fn new(color: COLORREF) -> Self {
        Self(unsafe { CreateSolidBrush(color) })
    }

    fn handle(&self) -> HBRUSH {
        if self.0.is_null() {
            unsafe { GetStockObject(BLACK_BRUSH) }
        } else {
            self.0
        }
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

thread_local! {
    static BACKGROUND_BRUSH: Brush = Brush::new(BACKGROUND);
    static FIELD_BRUSH: Brush = Brush::new(FIELD);
}

type AllowDarkModeForWindow = unsafe extern "system" fn(HWND, bool) -> bool;
type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FlushMenuThemes = unsafe extern "system" fn();
type ProcAddress = unsafe extern "system" fn() -> isize;

static ALLOW_WINDOW: OnceLock<Option<AllowDarkModeForWindow>> = OnceLock::new();

pub(super) fn init() {
    ALLOW_WINDOW.get_or_init(|| unsafe {
        let module = GetModuleHandleW(wide("uxtheme.dll").as_ptr());
        if module.is_null() {
            return None;
        }
        // Windows 11's classic controls and popup menus use this process-local theme preference.
        // These optional exports complement the explicit colors for the client area and caption.
        const SET_PREFERRED_APP_MODE: usize = 135;
        const FLUSH_MENU_THEMES: usize = 136;
        const ALLOW_DARK_MODE_FOR_WINDOW: usize = 133;
        let set_mode = GetProcAddress(module, SET_PREFERRED_APP_MODE as *const u8)?;
        let set_mode = std::mem::transmute::<ProcAddress, SetPreferredAppMode>(set_mode);
        const FORCE_DARK: i32 = 2;
        set_mode(FORCE_DARK);
        if let Some(flush) = GetProcAddress(module, FLUSH_MENU_THEMES as *const u8) {
            std::mem::transmute::<ProcAddress, FlushMenuThemes>(flush)();
        }
        GetProcAddress(module, ALLOW_DARK_MODE_FOR_WINDOW as *const u8)
            .map(|allow| std::mem::transmute::<ProcAddress, AllowDarkModeForWindow>(allow))
    });
}

fn allow_dark(hwnd: HWND) {
    if let Some(Some(allow)) = ALLOW_WINDOW.get() {
        unsafe { allow(hwnd, true) };
    }
}

pub(super) fn window(hwnd: HWND) {
    allow_dark(hwnd);
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
        (DWMWA_CAPTION_COLOR, BACKGROUND),
        (DWMWA_TEXT_COLOR, TEXT),
        (DWMWA_BORDER_COLOR, BORDER),
    ] {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&value as *const u32).cast(),
                size_of_val(&value) as u32,
            )
        };
    }
}

pub(super) fn control(hwnd: HWND, kind: &str) {
    let class = match kind {
        "BUTTON" | "LISTBOX" => "DarkMode_Explorer",
        "EDIT" | "COMBOBOX" => "DarkMode_CFD",
        _ => return,
    };
    set_theme(hwnd, class);
    if kind == "COMBOBOX" {
        let mut combo = COMBOBOXINFO {
            cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
            ..COMBOBOXINFO::default()
        };
        if unsafe { GetComboBoxInfo(hwnd, &mut combo) } != 0 && !combo.hwndList.is_null() {
            // Let WM_CTLCOLORLISTBOX paint the popup background between the owner-drawn rows.
            let unthemed = wide("");
            unsafe { SetWindowTheme(combo.hwndList, unthemed.as_ptr(), unthemed.as_ptr()) };
        }
    }
}

fn set_theme(hwnd: HWND, class: &str) {
    allow_dark(hwnd);
    unsafe { SetWindowTheme(hwnd, wide(class).as_ptr(), null()) };
}

pub(super) fn erase(hwnd: HWND, dc: HDC) -> LRESULT {
    let mut bounds = RECT::default();
    unsafe { GetClientRect(hwnd, &mut bounds) };
    BACKGROUND_BRUSH.with(|brush| unsafe { FillRect(dc, &bounds, brush.handle()) as LRESULT })
}

pub(super) fn control_colors(message: u32, dc: HDC, control: HWND) -> LRESULT {
    let id = unsafe { GetDlgCtrlID(control) };
    let field = message != WM_CTLCOLORSTATIC || matches!(id, PORT | PEER | DEFAULT | APP | KEY);
    let (text, background, mode, brush) = if field {
        (TEXT, FIELD, OPAQUE, &FIELD_BRUSH)
    } else {
        let text = match id {
            STATE => ACCENT,
            DETAIL | FILE | FEEDBACK | PIN => SECONDARY,
            _ => TEXT,
        };
        (text, BACKGROUND, TRANSPARENT, &BACKGROUND_BRUSH)
    };
    unsafe {
        SetTextColor(dc, text);
        SetBkColor(dc, background);
        SetBkMode(dc, mode as i32);
    }
    brush.with(|brush| brush.handle() as LRESULT)
}

pub(super) fn combo_item(draw: &DRAWITEMSTRUCT) {
    let dc = draw.hDC;
    let saved = unsafe { SaveDC(dc) };
    if saved == 0 {
        return;
    }

    let state = draw.itemState;
    let disabled = state & ODS_DISABLED != 0;
    let highlighted = !disabled && state & (ODS_SELECTED | ODS_COMBOBOXEDIT) == ODS_SELECTED;
    let fill = if highlighted { COMBO_SELECTION } else { FIELD };
    let text = if disabled { DISABLED } else { TEXT };

    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, fill);
        FillRect(dc, &draw.rcItem, brush);

        let control = draw.hwndItem;
        if draw.itemID != u32::MAX {
            let item = draw.itemID as usize;
            let length = SendMessageW(control, CB_GETLBTEXTLEN, item, 0);
            if length > 0 {
                let mut label = vec![0u16; length as usize + 1];
                let copied = SendMessageW(control, CB_GETLBTEXT, item, label.as_mut_ptr() as isize);
                if copied > 0 {
                    let font = SendMessageW(control, WM_GETFONT, 0, 0);
                    if font != 0 {
                        SelectObject(dc, font as _);
                    }
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, text);
                    let mut bounds = draw.rcItem;
                    let inset = scaled(6, GetDpiForWindow(control).max(96));
                    bounds.left += inset;
                    bounds.right -= inset;
                    DrawTextW(
                        dc,
                        label.as_ptr(),
                        copied as i32,
                        &mut bounds,
                        DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                }
            }
        }

        if state & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS {
            SetDCBrushColor(dc, ACCENT);
            FrameRect(dc, &draw.rcItem, brush);
        }
        RestoreDC(dc, saved);
    }
}

pub(super) fn button(draw: &NMCUSTOMDRAW) -> LRESULT {
    if draw.dwDrawStage != CDDS_PREPAINT {
        return CDRF_DODEFAULT as LRESULT;
    }
    let dc = draw.hdc;
    let saved = unsafe { SaveDC(dc) };
    if saved == 0 {
        return CDRF_DODEFAULT as LRESULT;
    }

    let id = draw.hdr.idFrom as i32;
    let control = draw.hdr.hwndFrom;
    let state = draw.uItemState;
    let (normal, hover, pressed) = if matches!(id, TOGGLE | SAVE) {
        (rgb(35, 67, 110), rgb(42, 80, 133), rgb(26, 52, 90))
    } else {
        (rgb(42, 49, 61), rgb(53, 63, 80), FIELD)
    };
    let (fill, text) = if state & CDIS_DISABLED != 0 {
        (FIELD, DISABLED)
    } else if state & CDIS_SELECTED != 0 {
        (pressed, TEXT)
    } else if state & CDIS_HOT != 0 {
        (hover, TEXT)
    } else {
        (normal, TEXT)
    };
    let border = if state & CDIS_FOCUS != 0 {
        ACCENT
    } else {
        BORDER
    };
    let label = control_text(control);

    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, fill);
        FillRect(dc, &draw.rc, brush);
        SetDCBrushColor(dc, border);
        FrameRect(dc, &draw.rc, brush);

        let font = SendMessageW(control, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, text);
        let mut bounds = draw.rc;
        let inset = scaled(6, GetDpiForWindow(control).max(96));
        bounds.left += inset;
        bounds.right -= inset;
        DrawTextW(
            dc,
            label.as_ptr(),
            label.len() as i32,
            &mut bounds,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        RestoreDC(dc, saved);
    }
    CDRF_SKIPDEFAULT as LRESULT
}
