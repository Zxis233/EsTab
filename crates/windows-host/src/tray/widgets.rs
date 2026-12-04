use super::theme;
use std::{io, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, WPARAM},
    Graphics::Gdi::{CreateFontW, DeleteObject, HFONT},
    System::SystemServices::{SS_ENDELLIPSIS, SS_RIGHT},
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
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
pub(super) const SHOW_PIN: i32 = 115;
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

const MIN_CLIENT_WIDTH: i32 = 735;
const MIN_CLIENT_HEIGHT: i32 = 650;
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
        let specs = [
            (TITLE, "STATIC", "EsTab", 0, 0),
            (STATE, "STATIC", "已停止", SS_RIGHT, 0),
            (
                DETAIL,
                "STATIC",
                "选择连接方式，然后启动接收器。",
                SS_ENDELLIPSIS,
                0,
            ),
            (CONNECTION, "STATIC", "连接", 0, 0),
            (TARGET_LABEL, "STATIC", "目标屏幕", 0, 0),
            (TARGET, "COMBOBOX", "", combos, 0),
            (MODE_LABEL, "STATIC", "连接方式", 0, 0),
            (MODE, "COMBOBOX", "", combos, 0),
            (PORT_LABEL, "STATIC", "端口", 0, 0),
            (PORT, "EDIT", "", edits | ES_NUMBER as u32, WS_EX_CLIENTEDGE),
            (
                TOGGLE,
                "BUTTON",
                "启动接收器",
                button | BS_DEFPUSHBUTTON as u32,
                0,
            ),
            (PEER_LABEL, "STATIC", "ADB 设备", 0, 0),
            (PEER, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (DEVICES, "COMBOBOX", "", combos, 0),
            (DISCOVER, "BUTTON", "刷新设备", button, 0),
            (PIN, "STATIC", "", SS_ENDELLIPSIS, 0),
            (SHOW_PIN, "BUTTON", "显示 PIN", button, 0),
            (NEW_PIN, "BUTTON", "生成新 PIN", button, 0),
            (PROFILES, "STATIC", "侧键设置", 0, 0),
            (ERASER_LABEL, "STATIC", "橡皮键", 0, 0),
            (ERASER, "COMBOBOX", "", combos, 0),
            (SWAP, "BUTTON", "互换侧键", button, 0),
            (DEFAULT_LABEL, "STATIC", "默认快捷键", 0, 0),
            (DEFAULT, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (APP_COLUMN, "STATIC", "应用程序", 0, 0),
            (KEY_COLUMN, "STATIC", "快捷键", 0, 0),
            (
                RULES,
                "LISTBOX",
                "",
                (LBS_NOTIFY | LBS_USETABSTOPS | LBS_NOINTEGRALHEIGHT) as u32
                    | WS_BORDER
                    | WS_TABSTOP
                    | WS_VSCROLL,
                0,
            ),
            (APP_LABEL, "STATIC", "应用 .exe", 0, 0),
            (APP, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (KEY_LABEL, "STATIC", "快捷键", 0, 0),
            (KEY, "EDIT", "", edits, WS_EX_CLIENTEDGE),
            (ADD, "BUTTON", "添加或更新", button, 0),
            (REMOVE, "BUTTON", "移除", button, 0),
            (FILE, "STATIC", "", SS_ENDELLIPSIS, 0),
            (FEEDBACK, "STATIC", "", SS_ENDELLIPSIS, 0),
            (SAVE, "BUTTON", "保存侧键设置", button, 0),
        ];
        for (id, kind, label, style, ex_style) in specs {
            let handle = unsafe {
                CreateWindowExW(
                    ex_style,
                    wide(kind).as_ptr(),
                    wide(label).as_ptr(),
                    WS_CHILD | WS_VISIBLE | style,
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
            theme::control(handle, kind);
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

    fn message(&self, id: i32, message: u32, w: WPARAM, l: LPARAM) -> isize {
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
        unsafe { ShowWindow(self.handle(id), if shown { SW_SHOW } else { SW_HIDE }) };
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
        let mut bounds = windows_sys::Win32::Foundation::RECT::default();
        unsafe { GetClientRect(self.window, &mut bounds) };
        let dpi = unsafe { GetDpiForWindow(self.window) }.max(96);
        let width = (bounds.right * 96 / dpi as i32).max(MIN_CLIENT_WIDTH);
        let height = (bounds.bottom * 96 / dpi as i32).max(MIN_CLIENT_HEIGHT);
        let right = width - 24;
        let rail = right - 127;
        let column = 306;
        let rule_edit = height - 139;
        let place = |id, x, y, w, h| unsafe {
            MoveWindow(
                self.handle(id),
                scaled(x, dpi),
                scaled(y, dpi),
                scaled(w, dpi),
                scaled(h, dpi),
                1,
            )
        };
        place(TITLE, 24, 13, 260, 41);
        place(STATE, right - 290, 21, 290, 31);
        place(DETAIL, 24, 62, right - 24, 25);
        place(CONNECTION, 24, 101, 240, 27);
        place(TARGET_LABEL, 338, 104, 80, 24);
        place(TARGET, 421, 96, right - 421, 206);
        place(MODE_LABEL, 24, 144, 90, 24);
        place(MODE, 114, 136, 245, 150);
        place(PORT_LABEL, 377, 144, 55, 24);
        place(PORT, 433, 136, 75, 31);
        place(TOGGLE, rail, 134, 127, 34);
        place(PEER_LABEL, 24, 188, 90, 24);
        place(PEER, 114, 180, rail - 126, 31);
        place(DEVICES, 114, 179, rail - 126, 175);
        place(DISCOVER, rail, 179, 127, 33);
        place(PIN, 24, 227, right - 241, 26);
        place(SHOW_PIN, right - 221, 221, 103, 33);
        place(NEW_PIN, right - 109, 221, 109, 33);
        place(PROFILES, 24, 276, 420, 29);
        place(ERASER_LABEL, 24, 323, 75, 24);
        place(ERASER, 104, 315, 190, 150);
        place(SWAP, 304, 314, 102, 34);
        place(DEFAULT_LABEL, 429, 323, 95, 24);
        place(DEFAULT, 533, 315, right - 533, 31);
        place(APP_COLUMN, 30, 365, 260, 22);
        place(KEY_COLUMN, column, 365, 190, 22);
        place(RULES, 24, 388, right - 24, rule_edit - 403);
        place(APP_LABEL, 24, rule_edit - 4, 180, 21);
        place(KEY_LABEL, column, rule_edit - 4, 151, 21);
        place(APP, 24, rule_edit + 21, column - 38, 31);
        place(KEY, column, rule_edit + 21, 153, 31);
        place(ADD, right - 207, rule_edit + 20, 113, 33);
        place(REMOVE, right - 83, rule_edit + 20, 83, 33);
        place(FILE, 24, height - 68, right - 164, 21);
        place(FEEDBACK, 24, height - 40, right - 170, 27);
        place(SAVE, right - 146, height - 51, 146, 36);
        // List-box tab units depend on its font's average character width.
        let tabs = [134i32];
        self.message(RULES, LB_SETTABSTOPS, tabs.len(), tabs.as_ptr() as LPARAM);
    }

    pub(super) fn min_track(window: HWND, info: &mut MINMAXINFO) {
        let dpi = unsafe { GetDpiForWindow(window) }.max(96);
        info.ptMinTrackSize.x = scaled(MIN_CLIENT_WIDTH + 24, dpi);
        info.ptMinTrackSize.y = scaled(MIN_CLIENT_HEIGHT + 60, dpi);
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
