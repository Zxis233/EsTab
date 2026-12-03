use crate::profile::Chord;
use estab_protocol::{PenFrame, Phase, Surface, Tool};
use std::{io, mem::size_of, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, POINT},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::{
        Controls::*,
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::{KeyboardAndMouse::*, Pointer::*},
        WindowsAndMessaging::*,
    },
};

pub fn init_dpi() -> io::Result<()> {
    if unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } == 0 {
        return Err(os_error("SetProcessDpiAwarenessContext"));
    }
    Ok(())
}

pub struct PenDevice {
    handle: HSYNTHETICPOINTERDEVICE,
}

impl PenDevice {
    pub fn new() -> io::Result<Self> {
        let handle = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
        if handle.is_null() {
            return Err(os_error("CreateSyntheticPointerDevice"));
        }
        Ok(Self { handle })
    }

    pub fn send(&self, frame: PenFrame, screen: POINT) -> io::Result<()> {
        let pointer_flags = match frame.phase {
            Phase::Hover => POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
            Phase::Down => POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN,
            Phase::Move => POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE,
            Phase::Up => POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
            Phase::Leave => POINTER_FLAG_UPDATE,
        };
        let contacting = matches!(frame.phase, Phase::Down | Phase::Move);
        let mut pen_flags = 0;
        if frame.tool == Tool::Eraser {
            pen_flags = PEN_FLAG_INVERTED;
            if contacting {
                pen_flags |= PEN_FLAG_ERASER;
            }
        }
        let pressure = if contacting {
            1 + (u32::from(frame.pressure) * 1023 + 32767) / 65535
        } else {
            0
        };
        let position = POINT {
            x: screen.x - unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) },
            y: screen.y - unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) },
        };
        let info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 {
                penInfo: POINTER_PEN_INFO {
                    pointerInfo: POINTER_INFO {
                        pointerType: PT_PEN,
                        pointerId: 1,
                        pointerFlags: pointer_flags,
                        ptPixelLocation: position,
                        ..POINTER_INFO::default()
                    },
                    penFlags: pen_flags,
                    penMask: PEN_MASK_PRESSURE,
                    pressure,
                    ..POINTER_PEN_INFO::default()
                },
            },
        };
        if unsafe { InjectSyntheticPointerInput(self.handle, &info, 1) } == 0 {
            return Err(os_error(&format!(
                "InjectSyntheticPointerInput ({:?} {:?})",
                frame.phase, frame.tool
            )));
        }
        Ok(())
    }
}

impl Drop for PenDevice {
    fn drop(&mut self) {
        unsafe { DestroySyntheticPointerDevice(self.handle) };
    }
}

#[derive(Clone, Copy)]
pub struct ScreenMap {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    source_width: f64,
    source_height: f64,
}

impl ScreenMap {
    pub fn primary(surface: Surface) -> Self {
        Self {
            left: 0,
            top: 0,
            width: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            height: unsafe { GetSystemMetrics(SM_CYSCREEN) },
            source_width: f64::from(surface.width),
            source_height: f64::from(surface.height),
        }
    }

    pub fn around(center: POINT) -> Self {
        Self {
            left: center.x - 115,
            top: center.y - 70,
            width: 231,
            height: 141,
            source_width: 231.0,
            source_height: 141.0,
        }
    }

    pub fn point(self, x: u16, y: u16) -> POINT {
        let scale = (self.source_width / f64::from(self.width))
            .min(self.source_height / f64::from(self.height));
        let active_width = f64::from(self.width) * scale / self.source_width;
        let active_height = f64::from(self.height) * scale / self.source_height;
        POINT {
            x: self.left + mapped_axis(x, self.width, active_width),
            y: self.top + mapped_axis(y, self.height, active_height),
        }
    }
}

fn mapped_axis(value: u16, screen_size: i32, active_fraction: f64) -> i32 {
    let centered = f64::from(value) / 65535.0 - 0.5;
    let normalized = (centered / active_fraction + 0.5).clamp(0.0, 1.0);
    (normalized * f64::from(screen_size - 1)).round() as i32
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn app_name(window: HWND) -> Option<String> {
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    let success = unsafe {
        let result = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(process);
        result
    };
    if success == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    Path::new(&path).file_name()?.to_str().map(str::to_owned)
}

pub fn send_shortcut(chord: &Chord) -> io::Result<()> {
    // Do not release a modifier the user is physically holding.
    let mut keys: Vec<_> = chord
        .modifiers
        .iter()
        .copied()
        .filter(|&key| unsafe { GetAsyncKeyState(i32::from(key)) } >= 0)
        .collect();
    if unsafe { GetAsyncKeyState(i32::from(chord.key)) } < 0 {
        return Ok(());
    }
    keys.push(chord.key);
    let mut events = Vec::with_capacity(keys.len() * 2);
    events.extend(keys.iter().map(|&key| keyboard_event(key, false)));
    events.extend(keys.iter().rev().map(|&key| keyboard_event(key, true)));
    let sent = unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent != events.len() as u32 {
        let error = os_error("SendInput");
        let sent = sent as usize;
        let released = sent.saturating_sub(keys.len());
        let still_held = sent.min(keys.len()) - released;
        let releases: Vec<_> = keys[..still_held]
            .iter()
            .rev()
            .map(|&key| keyboard_event(key, true))
            .collect();
        if !releases.is_empty() {
            unsafe {
                SendInput(
                    releases.len() as u32,
                    releases.as_ptr(),
                    size_of::<INPUT>() as i32,
                )
            };
        }
        return Err(error);
    }
    Ok(())
}

fn keyboard_event(key: u16, released: bool) -> INPUT {
    let mut flags = if released { KEYEVENTF_KEYUP } else { 0 };
    if matches!(
        key,
        VK_DELETE | VK_PRIOR | VK_NEXT | VK_HOME | VK_END | VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN
    ) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..KEYBDINPUT::default()
            },
        },
    }
}

pub fn wait_for_paint_canvas() -> io::Result<(HWND, ScreenMap)> {
    const HOTKEY_ID: i32 = 1;
    if unsafe { RegisterHotKey(null_mut(), HOTKEY_ID, MOD_NOREPEAT, u32::from(VK_F8)) } == 0 {
        return Err(os_error("RegisterHotKey (F8)"));
    }
    let result = (|| {
        println!("在 Windows 画图中打开空白画布并选择画笔。把鼠标移到画布中部，按 F8 开始测试。");
        loop {
            let mut msg = MSG::default();
            let received = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
            if received == -1 {
                return Err(os_error("GetMessageW"));
            }
            if received == 0 {
                return Err(io::Error::other("演示已取消"));
            }
            if msg.message != WM_HOTKEY || msg.wParam != HOTKEY_ID as usize {
                continue;
            }
            let window = foreground();
            if !app_name(window).is_some_and(|name| name.eq_ignore_ascii_case("mspaint.exe")) {
                println!("请先将 Windows 画图切到前台，再按 F8。");
                continue;
            }
            let mut center = POINT::default();
            if unsafe { GetCursorPos(&mut center) } == 0 {
                return Err(os_error("GetCursorPos"));
            }
            let map = ScreenMap::around(center);
            if [
                map.point(0, 0),
                map.point(0, u16::MAX),
                map.point(u16::MAX, 0),
                map.point(u16::MAX, u16::MAX),
            ]
            .into_iter()
            .all(|point| belongs_to(window, point))
            {
                return Ok((window, map));
            }
            println!("请把鼠标移到画布中部，为测试留出约 230 × 140 像素。");
        }
    })();
    unsafe { UnregisterHotKey(null_mut(), HOTKEY_ID) };
    result
}

pub fn belongs_to(window: HWND, point: POINT) -> bool {
    let found = unsafe { WindowFromPoint(point) };
    !found.is_null() && unsafe { GetAncestor(found, GA_ROOT) } == window
}

fn os_error(action: &str) -> io::Error {
    io::Error::other(format!("{action}: {}", io::Error::last_os_error()))
}
