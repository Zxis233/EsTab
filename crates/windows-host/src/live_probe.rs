use crate::{
    demo,
    profile::{ProfileStore, Profiles},
    receiver::{Event, Service, TargetMonitor},
    windows,
};
use estab_protocol::{PRIMARY, Packet, PenState, Phase, Surface};
use std::{
    cell::RefCell,
    io::{self, Write},
    net::{SocketAddr, TcpStream},
    ptr::null_mut,
    sync::{Arc, mpsc},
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
    let displays = windows::monitors()?;
    let target = displays
        .iter()
        .find(|monitor| !monitor.primary)
        .or_else(|| displays.first())
        .ok_or_else(|| io::Error::other("No display for the pen input test"))?;
    let scratch = ScratchWindow::new(target)?;
    println!("Testing pen delivery on {}", target.label());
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
    let mut expected_positions = Vec::new();
    for sample in demo::strokes(PRIMARY) {
        for frame in state.update(sample, sample.buttons & PRIMARY != 0) {
            let point = map.point(frame.x, frame.y);
            if windows::foreground() != scratch.0 || !windows::belongs_to(scratch.0, point) {
                return Err(io::Error::other("EsTab scratch window lost focus"));
            }
            if frame.phase == Phase::Down {
                expected_positions.push((point.x, point.y));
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
        let downs: Vec<_> = received
            .iter()
            .filter(|frame| frame.pointerInfo.pointerFlags & POINTER_FLAG_DOWN != 0)
            .collect();
        let tools: Vec<_> = downs
            .iter()
            .map(|frame| frame.penFlags & PEN_FLAG_ERASER != 0)
            .collect();
        assert_eq!(
            tools,
            [false, true, false],
            "expected pen, eraser, then pen"
        );
        let positions: Vec<_> = downs
            .iter()
            .map(|frame| {
                let point = frame.pointerInfo.ptPixelLocation;
                (point.x, point.y)
            })
            .collect();
        assert_eq!(positions, expected_positions);
        println!("GetPointerPenInfo: Down received at {positions:?}");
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
    drop(pen);
    if let Some(other) = displays.iter().find(|display| display.id != target.id) {
        verify_reconnect(&scratch, target, other)?;
    }
    Ok(())
}

const TABLET_SURFACE: Surface = Surface {
    width: 1280,
    height: 800,
};

fn verify_reconnect(
    scratch: &ScratchWindow,
    first: &windows::Monitor,
    next: &windows::Monitor,
) -> io::Result<()> {
    let selection = TargetMonitor::default();
    *selection.lock().unwrap() = Some(first.id.clone());
    let (_service, events) = Service::start(
        "127.0.0.1:0".parse().unwrap(),
        None,
        false,
        Arc::new(ProfileStore::new(Profiles::load(None)?)),
        Arc::clone(&selection),
    )?;
    let Ok(Event::Listening(address, _)) = events.recv_timeout(Duration::from_secs(2)) else {
        return Err(io::Error::other("Test receiver did not report its address"));
    };
    let mut tablet = connect_tablet(address, &events, first)?;
    *selection.lock().unwrap() = Some(next.id.clone());
    send_dot(scratch, &mut tablet, first)?;
    drop(tablet);
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(2)),
        Ok(Event::Disconnected)
    ));

    scratch.move_to(next)?;
    let mut tablet = connect_tablet(address, &events, next)?;
    send_dot(scratch, &mut tablet, next)?;
    println!("TCP reconnect: {} → {}", first.label(), next.label());
    Ok(())
}

fn connect_tablet(
    address: SocketAddr,
    events: &mpsc::Receiver<Event>,
    display: &windows::Monitor,
) -> io::Result<TcpStream> {
    let mut tablet = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    tablet.set_nodelay(true)?;
    tablet.write_all(&TABLET_SURFACE.encode())?;
    let event = events.recv_timeout(Duration::from_secs(2));
    let Ok(Event::Connected(_, _, _, Some(label))) = event else {
        return Err(io::Error::other(format!(
            "Unexpected test event: {event:?}"
        )));
    };
    assert_eq!(label, display.label());
    Ok(tablet)
}

fn send_dot(
    scratch: &ScratchWindow,
    tablet: &mut TcpStream,
    display: &windows::Monitor,
) -> io::Result<()> {
    let point = windows::ScreenMap::for_monitor(TABLET_SURFACE, display).point(32768, 32768);
    if windows::foreground() != scratch.0 || !windows::belongs_to(scratch.0, point) {
        return Err(io::Error::other("EsTab scratch window lost focus"));
    }
    RECEIVED.with_borrow_mut(Vec::clear);
    for contact in [false, true, false] {
        let report = Packet::Sample(demo::sample(32768, 32768, contact, 0, 20000));
        tablet.write_all(&report.encode())?;
        pump(Duration::from_millis(20));
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let down = RECEIVED.with_borrow(|events| {
            events
                .iter()
                .find(|event| event.pointerInfo.pointerFlags & POINTER_FLAG_DOWN != 0)
                .map(|event| event.pointerInfo.ptPixelLocation)
        });
        if let Some(down) = down {
            assert_eq!((down.x, down.y), (point.x, point.y));
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("Test window did not receive a pen down"));
        }
        pump(Duration::from_millis(10));
    }
}

struct ScratchWindow(HWND);

impl ScratchWindow {
    fn new(monitor: &windows::Monitor) -> io::Result<Self> {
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
        let (width, height) = (560.min(monitor.width), 400.min(monitor.height));
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                monitor.left + (monitor.width - width) / 2,
                monitor.top + (monitor.height - height) / 2,
                width,
                height,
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

    fn move_to(&self, monitor: &windows::Monitor) -> io::Result<()> {
        let (width, height) = (560.min(monitor.width), 400.min(monitor.height));
        if unsafe {
            SetWindowPos(
                self.0,
                null_mut(),
                monitor.left + (monitor.width - width) / 2,
                monitor.top + (monitor.height - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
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
