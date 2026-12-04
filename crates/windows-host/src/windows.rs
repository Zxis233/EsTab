use crate::profile::Chord;
use estab_protocol::{PenAngles, PenFrame, Phase, Surface, Tool};
use std::{
    io,
    mem::size_of,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::{
        DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW,
        EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
        MONITORINFOEXW,
    },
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
        let (tilt_x, tilt_y) = frame.angles.map(tilt_axes).unwrap_or_default();
        let pen_mask = match frame.angles {
            Some(_) => PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
            None => PEN_MASK_PRESSURE,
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
                    penMask: pen_mask,
                    pressure,
                    tiltX: tilt_x,
                    tiltY: tilt_y,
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

fn tilt_axes(angles: PenAngles) -> (i32, i32) {
    let tilt = (f64::from(angles.tilt_centidegrees) / 100.0).to_radians();
    let orientation = (f64::from(angles.orientation_centidegrees) / 100.0).to_radians();
    let (lean, upright) = tilt.sin_cos();
    let (right, up) = orientation.sin_cos();
    let project = |direction: f64| {
        // At 90 degrees, rounding error at a cardinal orientation must not tilt the other axis.
        if direction.abs() < 1e-12 {
            0
        } else {
            (lean * direction).atan2(upright).to_degrees().round() as i32
        }
    };
    // Android gives the direction the pen points, while Windows uses the direction the shaft leans.
    (project(-right), project(up))
}

impl Drop for PenDevice {
    fn drop(&mut self) {
        unsafe { DestroySyntheticPointerDevice(self.handle) };
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Monitor {
    pub id: String,
    handle: HMONITOR,
    device: String,
    pub primary: bool,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Monitor {
    fn number(&self) -> &str {
        self.device
            .strip_prefix(r"\\.\DISPLAY")
            .unwrap_or(&self.device)
    }

    pub(crate) fn label(&self) -> String {
        let role = if self.primary { "（主屏）" } else { "" };
        format!(
            "屏幕 {}{role} · {} × {}",
            self.number(),
            self.width,
            self.height
        )
    }

    pub(crate) fn is_current(&self) -> bool {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        if unsafe { GetMonitorInfoW(self.handle, &mut info) } == 0 {
            return false;
        }
        let bounds = info.rcMonitor;
        bounds.left == self.left
            && bounds.top == self.top
            && bounds.right == self.left + self.width
            && bounds.bottom == self.top + self.height
    }
}

pub(crate) fn monitors() -> io::Result<Vec<Monitor>> {
    let mut displays: Vec<Monitor> = Vec::new();
    // EnumDisplayMonitors calls the callback synchronously on this thread.
    if unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect_monitor),
            (&raw mut displays) as LPARAM,
        )
    } == 0
    {
        return Err(os_error("EnumDisplayMonitors"));
    }
    displays.sort_by_key(|display| {
        (
            !display.primary,
            display.number().parse::<u32>().unwrap_or(u32::MAX),
        )
    });
    Ok(displays)
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    displays: LPARAM,
) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) } == 0 {
        return 1;
    }
    let bounds = info.monitorInfo.rcMonitor;
    let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    if width < 1 || height < 1 {
        return 1;
    }
    let device = wide_string(&info.szDevice);
    let id = monitor_id(&info.szDevice).unwrap_or_else(|| device.clone());
    unsafe { &mut *(displays as *mut Vec<Monitor>) }.push(Monitor {
        id,
        handle: monitor,
        device,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        left: bounds.left,
        top: bounds.top,
        width,
        height,
    });
    1
}

fn wide_string(text: &[u16]) -> String {
    let count = text
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..count])
}

fn monitor_id(device: &[u16]) -> Option<String> {
    for index in 0.. {
        let mut display = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..DISPLAY_DEVICEW::default()
        };
        if unsafe {
            EnumDisplayDevicesW(
                device.as_ptr(),
                index,
                &mut display,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        } == 0
        {
            break;
        }
        if display.StateFlags & (DISPLAY_DEVICE_ACTIVE | DISPLAY_DEVICE_MIRRORING_DRIVER)
            == DISPLAY_DEVICE_ACTIVE
            && display.DeviceID[0] != 0
        {
            return Some(wide_string(&display.DeviceID));
        }
    }
    None
}

pub(crate) fn target_monitor<'a>(
    displays: &'a [Monitor],
    preferred: Option<&str>,
) -> io::Result<(&'a Monitor, bool)> {
    if let Some(monitor) = preferred.and_then(|id| {
        displays
            .iter()
            .find(|item| item.id.eq_ignore_ascii_case(id))
    }) {
        return Ok((monitor, false));
    }
    displays
        .iter()
        .find(|item| item.primary)
        .or_else(|| displays.first())
        .map(|monitor| (monitor, preferred.is_some()))
        .ok_or_else(|| io::Error::other("找不到可映射的屏幕"))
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
    pub(crate) fn for_monitor(surface: Surface, monitor: &Monitor) -> Self {
        Self {
            left: monitor.left,
            top: monitor.top,
            width: monitor.width,
            height: monitor.height,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_android_angles_to_signed_windows_tilt() {
        for (tilt, orientation, expected) in [
            (0, 4500, (0, 0)),
            (4500, 0, (0, 45)),
            (4500, 9000, (-45, 0)),
            (4500, -9000, (45, 0)),
            (4500, 18000, (0, -45)),
            (4500, 4500, (-35, 35)),
            (9000, 9000, (-90, 0)),
            (9000, -18000, (0, -90)),
        ] {
            assert_eq!(
                tilt_axes(PenAngles {
                    tilt_centidegrees: tilt,
                    orientation_centidegrees: orientation,
                }),
                expected,
            );
        }
    }

    #[test]
    fn selects_a_saved_display_and_maps_its_negative_desktop_coordinates() {
        let primary = Monitor {
            id: "primary".into(),
            handle: null_mut(),
            device: r"\\.\DISPLAY2".into(),
            primary: true,
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        };
        let portrait = Monitor {
            id: "portrait".into(),
            device: r"\\.\DISPLAY1".into(),
            primary: false,
            left: -1080,
            top: -370,
            width: 1080,
            height: 1920,
            ..primary.clone()
        };
        let displays = [portrait.clone(), primary.clone()];

        assert_eq!(target_monitor(&displays, None).unwrap(), (&primary, false));
        assert_eq!(
            target_monitor(&displays, Some("disconnected")).unwrap(),
            (&primary, true)
        );
        let (target, fallback) = target_monitor(&displays, Some("PORTRAIT")).unwrap();
        assert_eq!(target, &portrait);
        assert!(!fallback);

        let map = ScreenMap::for_monitor(
            Surface {
                width: 1280,
                height: 800,
            },
            target,
        );
        let first = map.point(0, 0);
        let last = map.point(u16::MAX, u16::MAX);
        let center = map.point(32768, 32768);
        assert_eq!((first.x, first.y), (-1080, -370));
        assert_eq!((last.x, last.y), (-1, 1549));
        assert_eq!((center.x, center.y), (-540, 590));
    }
}
