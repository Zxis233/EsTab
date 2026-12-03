use crate::{demo, windows};
use estab_protocol::{PRIMARY, PenState};
use std::{
    cell::RefCell,
    io,
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::Pointer::{
            GetPointerPenInfo, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_PEN_INFO,
        },
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static RECEIVED: RefCell<Vec<POINTER_PEN_INFO>> = const { RefCell::new(Vec::new()) };
}

#[test]
#[ignore = "opens a scratch window on the active Windows desktop"]
fn win32_pointer_delivery() -> io::Result<()> {
    windows::init_dpi()?;
    let scratch = ScratchWindow::new()?;
    eprintln!("Activate the EsTab scratch window to start the pen input test.");
    let limit = Instant::now() + Duration::from_secs(40);
    while windows::foreground() != scratch.0 {
        if Instant::now() >= limit || unsafe { IsWindow(scratch.0) } == 0 {
            return Err(io::Error::other(
                "EsTab scratch window did not become active",
            ));
        }
        pump(Duration::from_millis(20));
    }

    let map = windows::ScreenMap::around(scratch.center()?);
    let pen = windows::PenDevice::new()?;
    let mut state = PenState::default();
    for sample in demo::strokes(PRIMARY) {
        for frame in state.update(sample, sample.buttons & PRIMARY != 0) {
            let point = map.point(frame.x, frame.y);
            if windows::foreground() != scratch.0 || !windows::belongs_to(scratch.0, point) {
                return Err(io::Error::other("EsTab scratch window lost focus"));
            }
            pen.send(frame, point)?;
        }
        pump(demo::INTERVAL);
    }
    for frame in state.reset() {
        pen.send(frame, map.point(frame.x, frame.y))?;
    }
    pump(Duration::from_millis(80));

    RECEIVED.with_borrow(|received| {
        let tools: Vec<_> = received
            .iter()
            .filter(|frame| frame.pointerInfo.pointerFlags & POINTER_FLAG_DOWN != 0)
            .map(|frame| frame.penFlags & PEN_FLAG_ERASER != 0)
            .collect();
        assert_eq!(
            tools,
            [false, true, false],
            "expected pen, eraser, then pen"
        );
        let mut pressure = received
            .iter()
            .filter(|frame| frame.pointerInfo.pointerFlags & POINTER_FLAG_INCONTACT != 0)
            .filter(|frame| frame.penFlags & PEN_FLAG_ERASER == 0)
            .map(|frame| frame.pressure);
        let first = pressure.next().expect("no pressure received");
        let (min, max) = pressure.fold((first, first), |(min, max), value| {
            (min.min(value), max.max(value))
        });
        println!("GetPointerPenInfo: pressure {min}..{max}, tools Pen–Eraser–Pen");
        assert!(min <= 100 && max >= 850, "unexpected pressure {min}..{max}");
    });
    Ok(())
}

struct ScratchWindow(HWND);

impl ScratchWindow {
    fn new() -> io::Result<Self> {
        let class: Vec<u16> = "EsTabPointerTest\0".encode_utf16().collect();
        let title: Vec<u16> = "EsTab 笔事件测试\0".encode_utf16().collect();
        let instance = unsafe { GetModuleHandleW(null_mut()) };
        let properties = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(window_proc),
            lpszClassName: class.as_ptr(),
            ..WNDCLASSW::default()
        };
        if unsafe { RegisterClassW(&properties) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                560,
                400,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(window))
    }

    fn center(&self) -> io::Result<POINT> {
        let mut rect = RECT::default();
        if unsafe { GetClientRect(self.0, &mut rect) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut center = POINT {
            x: rect.right / 2,
            y: rect.bottom / 2,
        };
        if unsafe { ClientToScreen(self.0, &mut center) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(center)
    }
}

impl Drop for ScratchWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(message, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP) {
        let mut info = POINTER_PEN_INFO::default();
        if unsafe { GetPointerPenInfo((wparam & 0xffff) as u32, &mut info) } != 0 {
            RECEIVED.with_borrow_mut(|frames| frames.push(info));
            return 0;
        }
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn pump(duration: Duration) {
    let stop = Instant::now() + duration;
    while Instant::now() < stop {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe { DispatchMessageW(&message) };
        }
        thread::sleep(Duration::from_millis(1));
    }
}
