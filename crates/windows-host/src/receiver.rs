use crate::{
    profile::ProfileStore,
    wifi,
    windows::{self, Monitor, PenDevice, ScreenMap},
};
use estab_protocol::{Packet, PenFrame, PenState, Phase, Surface};
use std::{
    io::{self, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub(crate) const LOCAL: &str = "127.0.0.1:27183";
pub(crate) const TIMEOUT: Duration = Duration::from_secs(4);
pub(crate) type TargetMonitor = Arc<Mutex<Option<String>>>;

#[derive(Clone, Debug)]
pub(crate) enum WifiTarget {
    Listen(Vec<SocketAddr>),
    Connect(SocketAddr),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Transport {
    Usb,
    Wifi,
}

impl Transport {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Usb => "USB",
            Self::Wifi => "Wi-Fi",
        }
    }

    fn slot(self) -> usize {
        match self {
            Self::Usb => 0,
            Self::Wifi => 1,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Event {
    Listening(SocketAddr, bool),
    WifiTarget(WifiTarget),
    Pin(String),
    PinUsed,
    Pairing,
    Connected(Transport, Option<SocketAddr>, Surface, Option<String>),
    Disconnected,
    Problem(Transport, String),
    Trace(String),
}

impl Event {
    pub(crate) fn print(self) {
        match self {
            Self::Listening(address, dry) => {
                println!("监听 {address}{}", if dry { "（只记录事件）" } else { "" });
            }
            Self::WifiTarget(WifiTarget::Listen(addresses)) => {
                for address in addresses {
                    println!("Wi-Fi 地址 {address}");
                }
            }
            Self::WifiTarget(WifiTarget::Connect(address)) => {
                println!("Wi-Fi 将连接平板 {address}")
            }
            Self::Pin(pin) => println!("Wi-Fi 配对 PIN {pin}"),
            Self::Connected(transport, _, surface, display) => {
                let display = display
                    .map(|label| format!(" · {label}"))
                    .unwrap_or_default();
                println!(
                    "已连接采样端，绘写区域 {} × {}（{}）{display}",
                    surface.width,
                    surface.height,
                    transport.label()
                );
            }
            Self::Disconnected => println!("采样端已断开"),
            Self::Problem(transport, detail) => {
                eprintln!("{} 会话已结束: {detail}", transport.label())
            }
            Self::Trace(line) => println!("{line}"),
            Self::PinUsed | Self::Pairing => {}
        }
    }
}

fn emit(events: &Sender<Event>, event: Event) {
    let _ = events.send(event);
}

#[derive(Default)]
struct StopState {
    stopping: bool,
    sockets: [Option<TcpStream>; 2],
}

#[derive(Default)]
struct Control {
    state: Mutex<StopState>,
    changed: Condvar,
    refresh_pin: AtomicBool,
}

impl Control {
    fn stopping(&self) -> bool {
        self.state.lock().unwrap().stopping
    }

    fn wait(&self, interval: Duration) {
        let state = self.state.lock().unwrap();
        if !state.stopping {
            drop(self.changed.wait_timeout(state, interval).unwrap());
        }
    }

    fn track(&self, transport: Transport, stream: &TcpStream) -> io::Result<SocketLease<'_>> {
        let mut state = self.state.lock().unwrap();
        if state.stopping {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "接收器正在停止"));
        }
        state.sockets[transport.slot()] = Some(stream.try_clone()?);
        Ok(SocketLease {
            control: self,
            transport,
        })
    }

    fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        state.stopping = true;
        for stream in state.sockets.iter_mut().filter_map(Option::take) {
            let _ = stream.shutdown(Shutdown::Both);
        }
        self.changed.notify_all();
    }
}

struct SocketLease<'a> {
    control: &'a Control,
    transport: Transport,
}

impl Drop for SocketLease<'_> {
    fn drop(&mut self) {
        self.control.state.lock().unwrap().sockets[self.transport.slot()] = None;
    }
}

enum WifiEndpoint {
    Listeners(Vec<TcpListener>),
    Tablet(SocketAddr),
}

pub(crate) struct Service {
    control: Arc<Control>,
    workers: Vec<JoinHandle<()>>,
}

impl Service {
    pub(crate) fn start(
        usb_address: Option<SocketAddr>,
        wifi_target: Option<WifiTarget>,
        dry_run: bool,
        profiles: Arc<ProfileStore>,
        target_monitor: TargetMonitor,
    ) -> io::Result<(Self, mpsc::Receiver<Event>)> {
        let usb = usb_address
            .map(|address| bind_listener(address, Transport::Usb))
            .transpose()?;
        let wifi = wifi_target
            .map(|target| {
                let (endpoint, actual_target) = match target {
                    WifiTarget::Listen(addresses) => {
                        let listeners = addresses
                            .into_iter()
                            .map(|address| bind_listener(address, Transport::Wifi))
                            .collect::<io::Result<Vec<_>>>()?;
                        let actual = listeners
                            .iter()
                            .map(TcpListener::local_addr)
                            .collect::<io::Result<Vec<_>>>()?;
                        (
                            WifiEndpoint::Listeners(listeners),
                            WifiTarget::Listen(actual),
                        )
                    }
                    WifiTarget::Connect(address) => (WifiEndpoint::Tablet(address), target),
                };
                let (pairing, pin) = wifi::WifiPairing::load()?;
                Ok::<_, io::Error>((endpoint, actual_target, pairing, pin))
            })
            .transpose()?;

        let control = Arc::new(Control::default());
        let (events, receive_events) = mpsc::channel();
        let receiver = Arc::new(Receiver::new(profiles, dry_run, events, target_monitor));
        let mut service = Self {
            control: Arc::clone(&control),
            workers: Vec::new(),
        };
        if let Some(listener) = &usb {
            emit(
                &receiver.events,
                Event::Listening(listener.local_addr()?, dry_run),
            );
        }
        if let Some((endpoint, target, mut pairing, pin)) = wifi {
            emit(&receiver.events, Event::WifiTarget(target));
            emit(&receiver.events, Event::Pin(pin));
            let shared = Arc::clone(&receiver);
            let control = Arc::clone(&control);
            service
                .workers
                .push(
                    thread::Builder::new()
                        .name("EsTab Wi-Fi".into())
                        .spawn(move || {
                            run_wifi(endpoint, &shared, &control, &mut pairing);
                        })?,
                );
        }
        if let Some(listener) = usb {
            service
                .workers
                .push(
                    thread::Builder::new()
                        .name("EsTab USB".into())
                        .spawn(move || {
                            run_usb(listener, &receiver, &control);
                        })?,
                );
        }
        Ok((service, receive_events))
    }

    pub(crate) fn refresh_pin(&self) {
        self.control.refresh_pin.store(true, Ordering::Relaxed);
        self.control.changed.notify_all();
    }
}

fn bind_listener(address: SocketAddr, transport: Transport) -> io::Result<TcpListener> {
    let listener = TcpListener::bind(address).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("{} 地址 {address} 无法监听 · {error}", transport.label()),
        )
    })?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

impl Drop for Service {
    fn drop(&mut self) {
        self.control.stop();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn run_usb(listener: TcpListener, receiver: &Receiver, control: &Control) {
    while !control.stopping() {
        match listener.accept() {
            Ok((stream, _)) => {
                let result = (|| {
                    stream.set_nonblocking(false)?;
                    let _lease = control.track(Transport::Usb, &stream)?;
                    receiver.receive_usb(stream)
                })();
                report_issue(receiver, control, Transport::Usb, result);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                control.wait(Duration::from_millis(60));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                report_issue(receiver, control, Transport::Usb, Err(error));
                break;
            }
        }
    }
}

fn run_wifi(
    endpoint: WifiEndpoint,
    receiver: &Receiver,
    control: &Control,
    pairing: &mut wifi::WifiPairing,
) {
    while !control.stopping() {
        if control.refresh_pin.swap(false, Ordering::Relaxed) {
            match pairing.refresh_pin() {
                Ok(()) => emit(&receiver.events, Event::Pin(pairing.pin_code().to_owned())),
                Err(error) => report_issue(receiver, control, Transport::Wifi, Err(error)),
            }
        }
        let stream = match &endpoint {
            WifiEndpoint::Listeners(listeners) => match accept_wifi(listeners) {
                Ok(Some(stream)) => Some(stream),
                Ok(None) => {
                    control.wait(Duration::from_millis(60));
                    None
                }
                Err(error) => {
                    report_issue(receiver, control, Transport::Wifi, Err(error));
                    break;
                }
            },
            WifiEndpoint::Tablet(address) => {
                TcpStream::connect_timeout(address, Duration::from_millis(600)).ok()
            }
        };
        if let Some(stream) = stream {
            let result = (|| {
                stream.set_nonblocking(false)?;
                let _lease = control.track(Transport::Wifi, &stream)?;
                receiver.receive_wifi(stream, pairing)
            })();
            report_issue(receiver, control, Transport::Wifi, result);
        }
        if matches!(&endpoint, WifiEndpoint::Tablet(_)) {
            control.wait(Duration::from_millis(700));
        }
    }
}

fn accept_wifi(listeners: &[TcpListener]) -> io::Result<Option<TcpStream>> {
    for listener in listeners {
        match listener.accept() {
            Ok((stream, _)) => return Ok(Some(stream)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn report_issue(
    receiver: &Receiver,
    control: &Control,
    transport: Transport,
    result: io::Result<()>,
) {
    if let Err(error) = result
        && !control.stopping()
    {
        emit(
            &receiver.events,
            Event::Problem(transport, error.to_string()),
        );
    }
}

pub(crate) struct Receiver {
    active: Mutex<()>,
    dry_run: bool,
    profiles: Arc<ProfileStore>,
    target_monitor: TargetMonitor,
    events: Sender<Event>,
}

impl Receiver {
    pub(crate) fn new(
        profiles: Arc<ProfileStore>,
        dry_run: bool,
        events: Sender<Event>,
        target_monitor: TargetMonitor,
    ) -> Self {
        Self {
            active: Mutex::new(()),
            dry_run,
            profiles,
            target_monitor,
            events,
        }
    }

    pub(crate) fn claim(&self) -> io::Result<std::sync::MutexGuard<'_, ()>> {
        self.active
            .try_lock()
            .map_err(|_| io::Error::other("已有平板连接，请先断开原连接"))
    }

    fn receive_usb(&self, stream: TcpStream) -> io::Result<()> {
        let _active = self.claim()?;
        let peer = stream.peer_addr().ok();
        stream.set_read_timeout(Some(TIMEOUT))?;
        self.receive(stream, Transport::Usb, peer)
    }

    pub(crate) fn receive_wifi(
        &self,
        stream: TcpStream,
        pairing: &mut wifi::WifiPairing,
    ) -> io::Result<()> {
        let peer = stream.peer_addr().ok();
        let previous_pin = pairing.pin_code().to_owned();
        emit(&self.events, Event::Pairing);
        let authentication = pairing.authenticate(stream, TIMEOUT);
        if pairing.pin_code() != previous_pin {
            emit(&self.events, Event::Pin(pairing.pin_code().to_owned()));
        }
        let (mut stream, first_pairing) = authentication?;
        let _active = match self.claim() {
            Ok(guard) => guard,
            Err(error) => {
                stream.write_all(&[wifi::BUSY])?;
                stream.flush()?;
                return Err(error);
            }
        };
        pairing.finish(&mut stream, first_pairing)?;
        if first_pairing {
            emit(&self.events, Event::PinUsed);
        }
        self.receive(stream, Transport::Wifi, peer)
    }

    fn receive(
        &self,
        stream: impl Read + Write,
        transport: Transport,
        peer: Option<SocketAddr>,
    ) -> io::Result<()> {
        let mut profiles = self.profiles.snapshot();
        let mut reader = BufReader::new(stream);
        let surface = Surface::read(&mut reader)?;
        let preferred = self.target_monitor.lock().unwrap().clone();
        let (mut session, display) =
            Session::new(surface, self.dry_run, preferred.as_deref(), &self.events)?;
        emit(
            &self.events,
            Event::Connected(transport, peer, surface, display),
        );
        let mut pressed = None;
        let result = (|| {
            loop {
                let packet = match Packet::read(&mut reader) {
                    Ok(packet) => packet,
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                    Err(error) => return Err(error),
                };
                session.check_display()?;
                match packet {
                    Packet::Heartbeat => {
                        if matches!(transport, Transport::Wifi) {
                            reader.get_mut().write_all(&[wifi::HEARTBEAT_ACK])?;
                            reader.get_mut().flush()?;
                        }
                    }
                    Packet::Sample(sample) => {
                        if sample.in_range && !sample.contact && sample.buttons == 0 {
                            let latest = self.profiles.snapshot();
                            if !Arc::ptr_eq(&profiles, &latest) {
                                profiles = latest;
                                pressed = None;
                            }
                        }
                        let held = sample.buttons & profiles.shortcut_button != 0;
                        if sample.in_range {
                            if pressed.replace(held) == Some(false) && held {
                                let app = windows::app_name(windows::foreground());
                                if let Some(chord) = profiles.shortcut_for(app.as_deref()) {
                                    emit(
                                        &self.events,
                                        Event::Trace(format!(
                                            "快捷键 {:?} → {}",
                                            app.as_deref().unwrap_or("默认"),
                                            chord.text,
                                        )),
                                    );
                                    if !self.dry_run {
                                        windows::send_shortcut(chord)?;
                                    }
                                }
                            }
                        } else {
                            pressed = None;
                        }
                        for frame in session
                            .state
                            .update(sample, sample.buttons & profiles.eraser != 0)
                        {
                            session.send(frame)?;
                        }
                    }
                }
            }
        })();
        let reset = session.reset();
        emit(&self.events, Event::Disconnected);
        result.and(reset)
    }
}

struct Session<'a> {
    state: PenState,
    device: Option<(PenDevice, ScreenMap, Monitor)>,
    pressure_range: Option<(u16, u16)>,
    events: &'a Sender<Event>,
}

impl<'a> Session<'a> {
    fn new(
        surface: Surface,
        dry_run: bool,
        preferred: Option<&str>,
        events: &'a Sender<Event>,
    ) -> io::Result<(Self, Option<String>)> {
        let (device, label) = if dry_run {
            (None, None)
        } else {
            let displays = windows::monitors()?;
            let (monitor, fallback) = windows::target_monitor(&displays, preferred)?;
            let label = if fallback {
                format!("暂用 {}", monitor.label())
            } else {
                monitor.label()
            };
            let map = ScreenMap::for_monitor(surface, monitor);
            (Some((PenDevice::new()?, map, monitor.clone())), Some(label))
        };
        Ok((
            Self {
                state: PenState::default(),
                device,
                pressure_range: None,
                events,
            },
            label,
        ))
    }

    fn check_display(&self) -> io::Result<()> {
        if let Some((_, _, monitor)) = &self.device
            && !monitor.is_current()
        {
            return Err(io::Error::other("目标屏幕布局已变化，请重新连接平板"));
        }
        Ok(())
    }

    fn send(&mut self, frame: PenFrame) -> io::Result<()> {
        if let Some((device, map, _)) = &self.device {
            return device.send(frame, map.point(frame.x, frame.y));
        }
        match frame.phase {
            Phase::Down => {
                self.pressure_range = Some((frame.pressure, frame.pressure));
                emit(self.events, Event::Trace(format!("Down {:?}", frame.tool)));
            }
            Phase::Move => {
                if let Some((min, max)) = &mut self.pressure_range {
                    *min = (*min).min(frame.pressure);
                    *max = (*max).max(frame.pressure);
                }
            }
            Phase::Up => {
                if let Some((min, max)) = self.pressure_range.take() {
                    emit(
                        self.events,
                        Event::Trace(format!("Up {:?}  压感 {min}..{max}", frame.tool)),
                    );
                }
            }
            Phase::Leave => emit(self.events, Event::Trace(format!("Leave {:?}", frame.tool))),
            Phase::Hover => {}
        }
        Ok(())
    }

    fn reset(&mut self) -> io::Result<()> {
        let mut result = Ok(());
        for frame in self.state.reset() {
            // Try to withdraw the pointer even if sending the preceding frame failed.
            result = result.and(self.send(frame));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Button, Config, Profiles};
    use estab_protocol::{PRIMARY, SECONDARY, Sample};

    #[test]
    fn live_edit_waits_for_release_and_stop_finishes_the_active_stroke() {
        let profiles = Arc::new(ProfileStore::new(Profiles::load(None).unwrap()));
        let (service, events) = Service::start(
            Some("127.0.0.1:0".parse().unwrap()),
            None,
            true,
            Arc::clone(&profiles),
            TargetMonitor::default(),
        )
        .unwrap();
        let Ok(Event::Listening(address, _)) = events.recv_timeout(Duration::from_secs(2)) else {
            panic!("USB listener did not report its address");
        };
        let mut tablet = TcpStream::connect(address).unwrap();
        tablet
            .write_all(
                &Surface {
                    width: 1280,
                    height: 800,
                }
                .encode(),
            )
            .unwrap();
        let report = |tablet: &mut TcpStream, contact, buttons| {
            let sample = Sample {
                x: 2000,
                y: 3000,
                in_range: true,
                pressure: 15000,
                contact,
                buttons,
                ..Sample::default()
            };
            tablet.write_all(&Packet::Sample(sample).encode()).unwrap();
        };
        report(&mut tablet, false, 0);
        report(&mut tablet, true, PRIMARY);
        wait_for_trace(&events, "Down Eraser");
        let mut edited = Config::load(None).unwrap();
        edited.eraser_button = Button::Secondary;
        profiles.replace(Profiles::from_config(&edited).unwrap());

        report(&mut tablet, true, PRIMARY);
        report(&mut tablet, false, PRIMARY);
        wait_for_trace(&events, "Up Eraser");
        report(&mut tablet, false, 0);
        report(&mut tablet, true, SECONDARY);
        wait_for_trace(&events, "Down Eraser");

        drop(service);
        wait_for_trace(&events, "Up Eraser");
        wait_for_trace(&events, "Leave Eraser");
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(2)),
            Ok(Event::Disconnected)
        ));
    }

    fn wait_for_trace(events: &mpsc::Receiver<Event>, prefix: &str) {
        for _ in 0..12 {
            if let Event::Trace(line) = events.recv_timeout(Duration::from_secs(2)).unwrap() {
                assert!(!line.starts_with("快捷键"), "unexpected shortcut: {line}");
                if line.starts_with(prefix) {
                    return;
                }
            }
        }
        panic!("missing event {prefix}");
    }

    #[test]
    fn wifi_checks_each_listener_and_accepts_loopback_on_wildcard() {
        let first = bind_listener("127.0.0.1:0".parse().unwrap(), Transport::Wifi).unwrap();
        let second = bind_listener("0.0.0.0:0".parse().unwrap(), Transport::Wifi).unwrap();
        let first_address = first.local_addr().unwrap();
        let second_address =
            SocketAddr::new(first_address.ip(), second.local_addr().unwrap().port());
        let listeners = [first, second];
        assert!(accept_wifi(&listeners).unwrap().is_none());
        for address in [second_address, first_address] {
            let client = TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
            let accepted = accept_wifi(&listeners).unwrap().unwrap();
            assert_eq!(accepted.peer_addr().unwrap(), client.local_addr().unwrap());
        }
    }

    #[test]
    fn start_releases_the_first_address_if_a_later_address_is_occupied() {
        let first = TcpListener::bind("127.0.0.1:0").unwrap();
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let first_address = first.local_addr().unwrap();
        let occupied = other.local_addr().unwrap();
        drop(first);
        let result = Service::start(
            None,
            Some(WifiTarget::Listen(vec![first_address, occupied])),
            true,
            Arc::new(ProfileStore::new(Profiles::load(None).unwrap())),
            TargetMonitor::default(),
        );
        let error = result.err().expect("an occupied address must fail startup");
        assert!(error.to_string().contains(&occupied.to_string()));
        assert!(TcpListener::bind(first_address).is_ok());
    }
}
