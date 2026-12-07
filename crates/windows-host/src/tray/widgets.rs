use super::theme;
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{
        CreateFontW, DeleteObject, GetDC, GetTextMetricsW, HFONT, InvalidateRect, RDW_FRAME,
        RDW_INVALIDATE, RedrawWindow, ReleaseDC, SelectObject, TEXTMETRICW,
    },
    System::SystemServices::{SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_RIGHT},
    UI::{
        Controls::{EM_SETMARGINS, EM_SETSEL},
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        Input::KeyboardAndMouse::SetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) const TITLE: i32 = 101;
pub(super) const STATE: i32 = 102;
pub(super) const DETAIL: i32 = 103;
pub(super) const CONNECTION: i32 = 104;
pub(super) const MODE_LABEL: i32 = 105;
pub(super) const MODE: i32 = 106;
pub(super) const PORT_LABEL: i32 = 107;
pub(super) const PORT: i32 = 108;
pub(super) const TOGGLE: i32 = 109;
pub(super) const PEER_LABEL: i32 = 110;
pub(super) const PEER: i32 = 111;
pub(super) const DEVICES: i32 = 112;
pub(super) const DISCOVER: i32 = 113;
pub(super) const PIN: i32 = 114;
pub(super) const PIN_LABEL: i32 = 115;
pub(super) const NEW_PIN: i32 = 116;
pub(super) const PROFILES: i32 = 117;
pub(super) const ERASER_LABEL: i32 = 118;
pub(super) const ERASER: i32 = 119;
pub(super) const SWAP: i32 = 120;
pub(super) const DEFAULT_LABEL: i32 = 121;
pub(super) const DEFAULT: i32 = 122;
pub(super) const APP_COLUMN: i32 = 123;
pub(super) const KEY_COLUMN: i32 = 124;
pub(super) const RULES: i32 = 125;
pub(super) const APP_LABEL: i32 = 126;
pub(super) const APP: i32 = 127;
pub(super) const KEY_LABEL: i32 = 128;
pub(super) const KEY: i32 = 129;
pub(super) const ADD: i32 = 130;
pub(super) const REMOVE: i32 = 131;
pub(super) const FILE: i32 = 132;
pub(super) const FEEDBACK: i32 = 133;
pub(super) const SAVE: i32 = 134;
pub(super) const TARGET_LABEL: i32 = 135;
pub(super) const TARGET: i32 = 136;
pub(super) const LISTEN_ADDRESSES: i32 = 137;
pub(super) const ADDRESS_LIST: i32 = 138;
pub(super) const USB_HINT: i32 = 139;

const MIN_CLIENT_WIDTH: i32 = 735;
const MIN_CLIENT_HEIGHT: i32 = 650;
const ROW_HEIGHT: i32 = 32;
const EDIT_MARGIN: i32 = 6;
pub(super) const COMBO_ITEM_HEIGHT: i32 = 24;

pub(super) struct Widgets {
    window: HWND,
    controls: Vec<(i32, HWND)>,
    fonts: [HFONT; 3],
}

impl Widgets {
    pub(super) fn new(window: HWND, instance: HINSTANCE) -> io::Result<Self> {
        let mut widgets = Self {
            window,
            controls: Vec::new(),
            fonts: [null_mut(); 3],
        };
        let combos = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32
            | WS_VSCROLL
            | WS_TABSTOP;
        let edits = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
        let button = WS_TABSTOP;
        let label = SS_CENTERIMAGE;
        let specs = [
            (TITLE, "STATIC", "EsTab", label, 0),
            (STATE, "STATIC", "已停止", label | SS_RIGHT, 0),
            (
                DETAIL,
                "STATIC",
                "选择连接方式，然后启动接收器。",
                label | SS_ENDELLIPSIS,
                0,
            ),
            (CONNECTION, "STATIC", "连接", label, 0),
            (MODE_LABEL, "STATIC", "连接方式", label, 0),
            (MODE, "COMBOBOX", "", combos, 0),
            (PORT_LABEL, "STATIC", "端口", label, 0),
            (PORT, "EDIT", "", edits | ES_NUMBER as u32, WS_EX_CLIENTEDGE),
            (
                TOGGLE,
                "BUTTON",
                "启动接收器",
                button | BS_DEFPUSHBUTTON as u32,
                0,
            ),
            (PEER_LABEL, "STATIC", "ADB 设备", label, 0),
            (PEER, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (LISTEN_ADDRESSES, "BUTTON", "选择监听地址", button, 0),
            (
                ADDRESS_LIST,
                "LISTBOX",
                "",
                (LBS_NOTIFY
                    | LBS_MULTIPLESEL
                    | LBS_OWNERDRAWFIXED
                    | LBS_HASSTRINGS
                    | LBS_NOINTEGRALHEIGHT) as u32
                    | WS_BORDER
                    | WS_TABSTOP
                    | WS_VSCROLL,
                0,
            ),
            (DEVICES, "COMBOBOX", "", combos, 0),
            (DISCOVER, "BUTTON", "刷新设备", button, 0),
            (PIN_LABEL, "STATIC", "配对密码", label, 0),
            (
                PIN,
                "EDIT",
                "",
                edits | ES_READONLY as u32,
                WS_EX_CLIENTEDGE,
            ),
            (NEW_PIN, "BUTTON", "生成新 PIN", button, 0),
            (USB_HINT, "STATIC", "", label | SS_ENDELLIPSIS, 0),
            (TARGET_LABEL, "STATIC", "目标屏幕", label, 0),
            (TARGET, "COMBOBOX", "", combos, 0),
            (PROFILES, "STATIC", "侧键设置", label, 0),
            (ERASER_LABEL, "STATIC", "橡皮键", label, 0),
            (ERASER, "COMBOBOX", "", combos, 0),
            (DEFAULT_LABEL, "STATIC", "默认快捷键", label, 0),
            (DEFAULT, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (SWAP, "BUTTON", "互换侧键", button, 0),
            (APP_COLUMN, "STATIC", "应用程序", label, 0),
            (KEY_COLUMN, "STATIC", "快捷键", label, 0),
            (
                RULES,
                "LISTBOX",
                "",
                (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32
                    | WS_BORDER
                    | WS_TABSTOP
                    | WS_VSCROLL,
                0,
            ),
            (APP_LABEL, "STATIC", "应用 .exe", label, 0),
            (APP, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (KEY_LABEL, "STATIC", "快捷键", label, 0),
            (KEY, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (ADD, "BUTTON", "添加或更新", button, 0),
            (REMOVE, "BUTTON", "移除", button, 0),
            (FILE, "STATIC", "", label | SS_ENDELLIPSIS, 0),
            (FEEDBACK, "STATIC", "", label | SS_ENDELLIPSIS, 0),
            (SAVE, "BUTTON", "保存侧键设置", button, 0),
        ];
        for (id, kind, label, style, ex_style) in specs {
            let handle = unsafe {
                CreateWindowExW(
                    ex_style,
                    wide(kind).as_ptr(),
                    wide(label).as_ptr(),
                    WS_CHILD
                        | WS_CLIPSIBLINGS
                        | if id == ADDRESS_LIST { 0 } else { WS_VISIBLE }
                        | style,
                    0,
                    0,
                    1,
                    1,
                    window,
                    id as usize as HMENU,
                    instance,
                    null_mut(),
                )
            };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            if kind == "EDIT"
                && unsafe { SetWindowSubclass(handle, Some(edit_field), id as usize, 0) } == 0
            {
                return Err(io::Error::other("无法初始化输入框"));
            }
            theme::control(handle, id, kind);
            widgets.controls.push((id, handle));
        }
        widgets.refresh_fonts();
        for label in [
            "USB · ADB",
            "Wi-Fi · 平板连接电脑",
            "Wi-Fi · Windows 连接平板",
        ] {
            widgets.combo_push(MODE, label);
        }
        widgets.combo_push(ERASER, "Page Up · 主侧键");
        widgets.combo_push(ERASER, "Page Down · 副侧键");
        widgets.layout();
        Ok(widgets)
    }

    pub(super) fn handle(&self, id: i32) -> HWND {
        self.controls
            .iter()
            .find(|(value, _)| *value == id)
            .map(|(_, control)| *control)
            .unwrap_or(null_mut())
    }

    pub(super) fn message(&self, id: i32, message: u32, w: WPARAM, l: LPARAM) -> isize {
        unsafe { SendMessageW(self.handle(id), message, w, l) }
    }

    pub(super) fn text(&self, id: i32) -> String {
        String::from_utf16_lossy(&control_text(self.handle(id)))
    }

    pub(super) fn set(&self, id: i32, value: &str) {
        if self.text(id) != value {
            unsafe { SetWindowTextW(self.handle(id), wide(value).as_ptr()) };
        }
    }

    pub(super) fn visible(&self, id: i32, shown: bool) {
        if self.is_shown(id) != shown {
            unsafe { ShowWindow(self.handle(id), if shown { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    pub(super) fn is_shown(&self, id: i32) -> bool {
        unsafe { GetWindowLongW(self.handle(id), GWL_STYLE) as u32 & WS_VISIBLE != 0 }
    }

    pub(super) fn enabled(&self, id: i32, enabled: bool) {
        unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                self.handle(id),
                enabled.into(),
            )
        };
    }

    pub(super) fn combo_reset(&self, id: i32) {
        self.message(id, CB_RESETCONTENT, 0, 0);
    }

    pub(super) fn combo_push(&self, id: i32, text: &str) {
        self.message(id, CB_ADDSTRING, 0, wide(text).as_ptr() as LPARAM);
    }

    pub(super) fn combo_pick(&self, id: i32, index: usize) {
        self.message(id, CB_SETCURSEL, index, 0);
    }

    pub(super) fn combo_index(&self, id: i32) -> usize {
        let index = self.message(id, CB_GETCURSEL, 0, 0);
        usize::try_from(index).unwrap_or_default()
    }

    pub(super) fn list_set(
        &self,
        items: impl IntoIterator<Item = String>,
        selected: Option<usize>,
    ) {
        self.message(RULES, LB_RESETCONTENT, 0, 0);
        for item in items {
            self.message(RULES, LB_ADDSTRING, 0, wide(&item).as_ptr() as LPARAM);
        }
        self.message(RULES, LB_SETCURSEL, selected.unwrap_or(usize::MAX), 0);
    }

    pub(super) fn list_index(&self) -> Option<usize> {
        usize::try_from(self.message(RULES, LB_GETCURSEL, 0, 0)).ok()
    }

    pub(super) fn refresh_fonts(&mut self) {
        let dpi = unsafe { GetDpiForWindow(self.window) }.max(96);
        let font = |size, bold| unsafe {
            CreateFontW(
                -scaled(size, dpi),
                0,
                0,
                0,
                if bold { 700 } else { 400 },
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Microsoft YaHei UI").as_ptr(),
            )
        };
        let previous = std::mem::replace(
            &mut self.fonts,
            [font(15, false), font(18, true), font(28, true)],
        );
        for (id, hwnd) in &self.controls {
            let index = match *id {
                TITLE => 2,
                CONNECTION | PROFILES | STATE => 1,
                _ => 0,
            };
            unsafe {
                SendMessageW(*hwnd, WM_SETFONT, self.fonts[index] as usize, 1);
                if matches!(*id, TARGET | MODE | DEVICES | ERASER) {
                    let height = scaled(COMBO_ITEM_HEIGHT, dpi) as LPARAM;
                    SendMessageW(*hwnd, CB_SETITEMHEIGHT, 0, height);
                    SendMessageW(*hwnd, CB_SETITEMHEIGHT, usize::MAX, height);
                    let mut frame = RECT::default();
                    if GetWindowRect(*hwnd, &mut frame) != 0 {
                        // The combo's selection field height excludes its native frame.
                        let adjustment = scaled(ROW_HEIGHT, dpi) - (frame.bottom - frame.top);
                        SendMessageW(
                            *hwnd,
                            CB_SETITEMHEIGHT,
                            usize::MAX,
                            height + adjustment as LPARAM,
                        );
                    }
                } else if matches!(*id, ADDRESS_LIST | RULES) {
                    let default_height = scaled(COMBO_ITEM_HEIGHT, dpi);
                    let height = if *id == RULES {
                        text_line_height(*hwnd).unwrap_or(default_height)
                    } else {
                        default_height
                    };
                    SendMessageW(*hwnd, LB_SETITEMHEIGHT, 0, height as LPARAM);
                } else if matches!(*id, PORT | PEER | PIN | DEFAULT | APP | KEY) {
                    let margin = scaled(EDIT_MARGIN, dpi) as LPARAM;
                    SendMessageW(
                        *hwnd,
                        EM_SETMARGINS,
                        (EC_LEFTMARGIN | EC_RIGHTMARGIN) as WPARAM,
                        margin | margin << 16,
                    );
                    SetWindowPos(
                        *hwnd,
                        null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }
        for font in previous {
            if !font.is_null() {
                unsafe { DeleteObject(font) };
            }
        }
    }

    pub(super) fn layout(&self) {
        let mut bounds = RECT::default();
        unsafe { GetClientRect(self.window, &mut bounds) };
        let dpi = unsafe { GetDpiForWindow(self.window) }.max(96);
        let width = (bounds.right * 96 / dpi as i32).max(MIN_CLIENT_WIDTH);
        let height = (bounds.bottom * 96 / dpi as i32).max(MIN_CLIENT_HEIGHT);
        let inset = 24;
        let gap = 12;
        let label_width = 96;
        let field = inset + label_width + gap;
        let right = width - inset;
        let action_width = 132;
        let action = right - action_width;
        let field_end = action - gap;
        let field_width = field_end - field;
        let place = |id, x, y, w, h| unsafe {
            SetWindowPos(
                self.handle(id),
                null_mut(),
                scaled(x, dpi),
                scaled(y, dpi),
                scaled(w, dpi),
                scaled(h, dpi),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        };
        place(TITLE, inset, 16, 260, 38);
        place(STATE, right - 260, 16, 260, 38);
        place(DETAIL, inset, 60, right - inset, 26);
        place(CONNECTION, inset, 96, 240, 26);

        let mode_row = 128;
        let address_row = mode_row + ROW_HEIGHT + 10;
        let pin_row = address_row + ROW_HEIGHT + 10;
        let target_row = pin_row + ROW_HEIGHT + 10;
        for (label, row) in [
            (MODE_LABEL, mode_row),
            (PEER_LABEL, address_row),
            (PIN_LABEL, pin_row),
            (TARGET_LABEL, target_row),
        ] {
            place(label, inset, row, label_width, ROW_HEIGHT);
        }
        let port_width = 80;
        let port = field_end - port_width;
        let port_label = port - 42;
        place(MODE, field, mode_row, port_label - gap - field, 150);
        place(PORT_LABEL, port_label, mode_row, 36, ROW_HEIGHT);
        place(PORT, port, mode_row, port_width, ROW_HEIGHT);
        place(PEER, field, address_row, field_width, ROW_HEIGHT);
        place(
            LISTEN_ADDRESSES,
            field,
            address_row,
            field_width,
            ROW_HEIGHT,
        );
        place(DEVICES, field, address_row, field_width, 175);
        place(PIN, field, pin_row, field_width, ROW_HEIGHT);
        place(USB_HINT, field, pin_row, field_width, ROW_HEIGHT);
        place(TARGET, field, target_row, field_width, 206);
        for (button, row) in [
            (TOGGLE, mode_row),
            (DISCOVER, address_row),
            (NEW_PIN, pin_row),
        ] {
            place(button, action, row, action_width, ROW_HEIGHT);
        }

        place(PROFILES, inset, 308, 260, 26);
        let settings_row = 344;
        let eraser_width = 184;
        let default_label = field + eraser_width + gap;
        let default_field = default_label + label_width;
        place(ERASER_LABEL, inset, settings_row, label_width, ROW_HEIGHT);
        place(ERASER, field, settings_row, eraser_width, 150);
        place(
            DEFAULT_LABEL,
            default_label,
            settings_row,
            label_width,
            ROW_HEIGHT,
        );
        place(
            DEFAULT,
            default_field,
            settings_row,
            field_end - default_field,
            ROW_HEIGHT,
        );
        place(SWAP, action, settings_row, action_width, ROW_HEIGHT);

        let save_row = height - inset - ROW_HEIGHT;
        let file_row = save_row - 20;
        let edit_row = file_row - gap - ROW_HEIGHT;
        let edit_labels = edit_row - 22;
        let add_x = action - gap - action_width;
        let edit_end = add_x - gap;
        let app_width = (edit_end - inset - gap) * 3 / 5;
        let key_column = inset + app_width + gap;
        let list_top = 414;
        place(APP_COLUMN, inset, 390, app_width, 22);
        place(KEY_COLUMN, key_column, 390, edit_end - key_column, 22);
        place(
            RULES,
            inset,
            list_top,
            right - inset,
            edit_labels - gap - list_top,
        );
        place(APP_LABEL, inset, edit_labels, app_width, 22);
        place(
            KEY_LABEL,
            key_column,
            edit_labels,
            edit_end - key_column,
            22,
        );
        place(APP, inset, edit_row, app_width, ROW_HEIGHT);
        place(KEY, key_column, edit_row, edit_end - key_column, ROW_HEIGHT);
        place(ADD, add_x, edit_row, action_width, ROW_HEIGHT);
        place(REMOVE, action, edit_row, action_width, ROW_HEIGHT);
        place(FILE, inset, file_row, right - inset, 20);
        place(FEEDBACK, inset, save_row, field_end - inset, ROW_HEIGHT);
        place(SAVE, action, save_row, action_width, ROW_HEIGHT);
        unsafe { InvalidateRect(self.handle(RULES), null(), 0) };

        let rows = self.message(ADDRESS_LIST, LB_GETCOUNT, 0, 0).clamp(1, 6) as i32;
        let flags = if self.is_shown(ADDRESS_LIST) {
            0
        } else {
            SWP_NOZORDER
        };
        unsafe {
            SetWindowPos(
                self.handle(ADDRESS_LIST),
                HWND_TOP,
                scaled(field, dpi),
                scaled(address_row, dpi) + scaled(ROW_HEIGHT, dpi),
                scaled(field_width, dpi),
                rows * scaled(COMBO_ITEM_HEIGHT, dpi) + scaled(2, dpi),
                SWP_NOACTIVATE | flags,
            );
        }
    }

    pub(super) fn min_track(window: HWND, info: &mut MINMAXINFO) {
        let dpi = unsafe { GetDpiForWindow(window) }.max(96);
        let mut bounds = RECT {
            right: scaled(MIN_CLIENT_WIDTH, dpi),
            bottom: scaled(MIN_CLIENT_HEIGHT, dpi),
            ..RECT::default()
        };
        unsafe {
            AdjustWindowRectExForDpi(
                &mut bounds,
                GetWindowLongW(window, GWL_STYLE) as u32,
                0,
                GetWindowLongW(window, GWL_EXSTYLE) as u32,
                dpi,
            );
        }
        info.ptMinTrackSize.x = bounds.right - bounds.left;
        info.ptMinTrackSize.y = bounds.bottom - bounds.top;
    }
}

unsafe extern "system" fn edit_field(
    field: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_NCCALCSIZE if l != 0 => {
            let result = unsafe { DefSubclassProc(field, message, w, l) };
            if let Some(height) = text_line_height(field) {
                // Both forms of WM_NCCALCSIZE start with the new client rectangle.
                let client = unsafe { &mut *(l as *mut RECT) };
                let padding = client.bottom - client.top - height;
                if padding > 0 {
                    client.top += padding / 2;
                    client.bottom -= padding - padding / 2;
                    return 0;
                }
            }
            return result;
        }
        WM_NCPAINT if theme::edit_frame(field) => return 0,
        // The padding is part of the input field's hit area.
        WM_NCHITTEST => return HTCLIENT as LRESULT,
        WM_LBUTTONDBLCLK if id == PIN as usize => {
            let text = control_text(field);
            if text.len() == 6
                && text
                    .iter()
                    .all(|unit| (u16::from(b'0')..=u16::from(b'9')).contains(unit))
            {
                unsafe {
                    SetFocus(field);
                    SendMessageW(field, EM_SETSEL, 0, -1);
                    SendMessageW(field, WM_COPY, 0, 0);
                }
                return 0;
            }
        }
        WM_NCDESTROY => {
            unsafe { RemoveWindowSubclass(field, Some(edit_field), id) };
        }
        _ => {}
    }
    let result = unsafe { DefSubclassProc(field, message, w, l) };
    if matches!(message, WM_SETFOCUS | WM_KILLFOCUS) {
        unsafe { RedrawWindow(field, null(), null_mut(), RDW_INVALIDATE | RDW_FRAME) };
    }
    result
}

fn text_line_height(control: HWND) -> Option<i32> {
    let mut metrics = TEXTMETRICW::default();
    unsafe {
        let dc = GetDC(control);
        if dc.is_null() {
            return None;
        }
        let font = SendMessageW(control, WM_GETFONT, 0, 0);
        let previous = SelectObject(dc, font as _);
        let measured = GetTextMetricsW(dc, &mut metrics) != 0;
        if !previous.is_null() {
            SelectObject(dc, previous);
        }
        ReleaseDC(control, dc);
        measured.then_some(metrics.tmHeight)
    }
}

impl Drop for Widgets {
    fn drop(&mut self) {
        for font in self.fonts {
            if !font.is_null() {
                unsafe { DeleteObject(font) };
            }
        }
    }
}

pub(super) fn scaled(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(super) fn control_text(control: HWND) -> Vec<u16> {
    let length = unsafe { GetWindowTextLengthW(control) };
    let mut utf16 = vec![0u16; (length + 1) as usize];
    let copied = unsafe { GetWindowTextW(control, utf16.as_mut_ptr(), utf16.len() as i32) };
    utf16.truncate(copied as usize);
    utf16
}
