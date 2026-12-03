use super::widgets::wide;
use std::{mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, POINT, RECT},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub(super) const CALLBACK: u32 = WM_APP + 10;
pub(super) const MENU_SHOW: u32 = 1;
pub(super) const MENU_TOGGLE: u32 = 2;
pub(super) const MENU_EXIT: u32 = 3;
const ICON_ID: u32 = 1;
const APP_ICON_RESOURCE: *const u16 = 101usize as *const u16; // app-icon.rc

pub(super) struct Icon {
    window: HWND,
    icon: HICON,
    owns_icon: bool,
    added: bool,
    tooltip: String,
    pub taskbar_created: u32,
}

impl Icon {
    pub(super) fn new(window: HWND, instance: HINSTANCE) -> Self {
        let mut pen = unsafe { LoadIconW(instance, APP_ICON_RESOURCE) };
        let generated = pen.is_null();
        if generated {
            pen = make_icon(instance);
        }
        let icon = if pen.is_null() {
            unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
        } else {
            pen
        };
        unsafe {
            SendMessageW(window, WM_SETICON, ICON_BIG as usize, icon as isize);
            SendMessageW(window, WM_SETICON, ICON_SMALL as usize, icon as isize);
        }
        Self {
            window,
            icon,
            owns_icon: generated && !pen.is_null(),
            added: false,
            tooltip: "EsTab · 已停止".into(),
            taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: CALLBACK,
            hIcon: self.icon,
            ..NOTIFYICONDATAW::default()
        };
        for (dest, value) in data.szTip[..127]
            .iter_mut()
            .zip(self.tooltip.encode_utf16())
        {
            *dest = value;
        }
        data
    }

    pub(super) fn add(&mut self) {
        let mut data = self.data();
        self.added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
        if self.added {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
        }
    }

    pub(super) fn update(&mut self, state: &str) {
        let tooltip = format!("EsTab · {state}");
        if self.added && tooltip != self.tooltip {
            self.tooltip = tooltip;
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data()) };
        }
    }

    pub(super) fn can_hide(&self) -> bool {
        self.added
    }

    pub(super) fn remove(&mut self) {
        if self.added {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
            self.added = false;
        }
    }

    pub(super) fn menu(&self, state: &str, action: &str, enabled: bool) -> u32 {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 0;
            }
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(state).as_ptr());
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_SHOW as usize,
                wide("打开设置").as_ptr(),
            );
            AppendMenuW(
                menu,
                MF_STRING | if enabled { 0 } else { MF_GRAYED },
                MENU_TOGGLE as usize,
                wide(action).as_ptr(),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_EXIT as usize,
                wide("退出 EsTab").as_ptr(),
            );
            SetForegroundWindow(self.window);
            let point = self.anchor();
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                self.window,
                null_mut(),
            );
            PostMessageW(self.window, WM_NULL, 0, 0);
            Shell_NotifyIconW(NIM_SETFOCUS, &self.data());
            DestroyMenu(menu);
            selected as u32
        }
    }

    fn anchor(&self) -> POINT {
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            ..NOTIFYICONIDENTIFIER::default()
        };
        let mut bounds = RECT::default();
        if unsafe { Shell_NotifyIconGetRect(&identifier, &mut bounds) } >= 0 {
            POINT {
                x: (bounds.left + bounds.right) / 2,
                y: bounds.top,
            }
        } else {
            let mut point = POINT::default();
            unsafe { GetCursorPos(&mut point) };
            point
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        self.remove();
        if self.owns_icon {
            unsafe { DestroyIcon(self.icon) };
        }
    }
}

fn make_icon(instance: HINSTANCE) -> HICON {
    let mut mask = [255u8; 32 * 4];
    let mut image = [0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let px = x as i32;
            let py = y as i32;
            let dx = px - px.clamp(8, 23);
            let dy = py - py.clamp(8, 23);
            if dx * dx + dy * dy >= 45 {
                continue;
            }
            let row = 31 - y;
            mask[row * 4 + x / 8] &= !(0x80 >> (x % 8));
            let diagonal = px + py;
            let pen = (29..=34).contains(&diagonal) && (9..=23).contains(&px);
            let nib = (30..=33).contains(&diagonal) && (7..=10).contains(&px);
            let start = (row * 32 + x) * 4;
            image[start..start + 4].copy_from_slice(if pen || nib {
                &[255, 255, 255, 255]
            } else {
                &[155, 92, 32, 255]
            });
        }
    }
    unsafe { CreateIcon(instance, 32, 32, 1, 32, mask.as_ptr(), image.as_ptr()) }
}
