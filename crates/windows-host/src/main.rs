mod demo;
mod profile;
mod wifi;
mod windows;

#[cfg(test)]
mod live_probe;

use estab_protocol::{Packet, PenFrame, PenState, Phase, SECONDARY, Surface};
use profile::Profiles;
use std::{
    env,
    io::{self, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};
use windows::{PenDevice, ScreenMap};

const LOCAL: &str = "127.0.0.1:27183";
const TIMEOUT: Duration = Duration::from_secs(4);

fn main() {
    if let Err(error) = run() {
        eprintln!("EsTab: {error}");
        std::process::exit(1);
    }
}

fn run() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let command = args.next();
    let mut address: SocketAddr = LOCAL.parse().unwrap();
    let mut dry_run = false;
    let mut profiles = None;
    let mut wifi_target = None;

    match command.as_deref() {
        None | Some("-h" | "--help" | "help") => {
            println!(
                "EsTab Windows {}\n\
                 estab-host serve [--dry-run] [--addr 127.0.0.1:27183] [--wifi 电脑IP:27183 | --tablet 平板IP:27183] [--profiles profiles.toml]\n\
                 estab-host simulate [--addr 127.0.0.1:27183]\n\
                 estab-host paint-demo\n\
                 本机模拟时先启动 serve --dry-run，再运行 simulate。",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        Some("paint-demo") if args.next().is_none() => {
            windows::init_dpi()?;
            return demo::paint();
        }
        Some("serve" | "simulate") => {}
        _ => return Err(argument("未知命令，请用 --help 查看用法")),
    }

    let serving = command.as_deref() == Some("serve");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" if serving => dry_run = true,
            "--profiles" if serving => {
                profiles = Some(PathBuf::from(
                    args.next().ok_or_else(|| argument("缺少配置文件路径"))?,
                ));
            }
            "--addr" => {
                address = args
                    .next()
                    .ok_or_else(|| argument("缺少 TCP 地址"))?
                    .parse()
                    .map_err(|_| argument("TCP 地址应如 127.0.0.1:27183"))?;
                if !address.ip().is_loopback() {
                    return Err(argument(
                        "--addr 是 USB 和本机模拟的回环地址，局域网请使用 --wifi 或 --tablet",
                    ));
                }
            }
            "--wifi" | "--tablet" if serving => {
                if wifi_target.is_some() {
                    return Err(argument("--wifi 和 --tablet 请选择一种"));
                }
                let endpoint: SocketAddr = args
                    .next()
                    .ok_or_else(|| argument("缺少 Wi-Fi 连接地址"))?
                    .parse()
                    .map_err(|_| argument("Wi-Fi 地址应如 192.168.1.10:27183"))?;
                if endpoint.ip().is_unspecified()
                    || endpoint.ip().is_loopback()
                    || endpoint.ip().is_multicast()
                {
                    return Err(argument(
                        "请输入电脑或平板的局域网 IP，例如 192.168.1.10:27183",
                    ));
                }
                wifi_target = if arg == "--wifi" {
                    Some(WifiTarget::Listen(endpoint))
                } else {
                    if endpoint.port() == 0 {
                        return Err(argument("平板端口应为 1–65535"));
                    }
                    Some(WifiTarget::Connect(endpoint))
                };
            }
            _ => return Err(argument(format!("未知选项 {arg}"))),
        }
    }
    if serving {
        if !dry_run {
            windows::init_dpi()?;
        }
        serve(
            address,
            wifi_target,
            dry_run,
            Profiles::load(profiles.as_deref())?,
        )
    } else {
        simulate(address)
    }
}

fn simulate(address: SocketAddr) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_nodelay(true)?;
    let surface = Surface {
        width: 2560,
        height: 1600,
    };
    stream.write_all(&surface.encode())?;
    stream.write_all(&Packet::Heartbeat.encode())?;
    let mut trace = demo::strokes(estab_protocol::PRIMARY);
    trace.extend([
        demo::sample(54_000, 48_000, false, SECONDARY, 0),
        demo::sample(54_000, 48_000, false, 0, 0),
        demo::sample(10_000, 54_000, true, 0, 12_000),
    ]);
    for (index, mut sample) in trace.into_iter().enumerate() {
        sample.time_ms = index as u64 * demo::INTERVAL.as_millis() as u64;
        stream.write_all(&Packet::Sample(sample).encode())?;
        thread::sleep(demo::INTERVAL);
    }
    println!("已发送压感、橡皮、侧键样本。最后一笔保持接触后断开 TCP，用于检查自动收笔。");
    Ok(())
}

enum WifiTarget {
    Listen(SocketAddr),
    Connect(SocketAddr),
}

enum WifiEndpoint {
    Listener(TcpListener),
    Tablet(SocketAddr),
}

fn serve(
    address: SocketAddr,
    wifi_target: Option<WifiTarget>,
    dry_run: bool,
    profiles: Profiles,
) -> io::Result<()> {
    let listener = TcpListener::bind(address)?;
    let wifi = wifi_target
        .map(|target| {
            let endpoint = match target {
                WifiTarget::Listen(address) => {
                    let listener = TcpListener::bind(address).map_err(|error| {
                        io::Error::other(format!("Wi-Fi 地址 {address} 无法监听: {error}"))
                    })?;
                    WifiEndpoint::Listener(listener)
                }
                WifiTarget::Connect(address) => WifiEndpoint::Tablet(address),
            };
            let (pairing, code) = wifi::WifiPairing::load()?;
            Ok::<_, io::Error>((endpoint, pairing, code))
        })
        .transpose()?;
    let receiver = Arc::new(Receiver {
        active: Mutex::new(()),
        dry_run,
        profiles,
    });
    println!(
        "监听 {}{}",
        listener.local_addr()?,
        if dry_run { "（只记录事件）" } else { "" }
    );
    if let Some((endpoint, mut pairing, code)) = wifi {
        match &endpoint {
            WifiEndpoint::Listener(listener) => println!("Wi-Fi 地址 {}", listener.local_addr()?),
            WifiEndpoint::Tablet(address) => println!("Wi-Fi 将连接平板 {address}"),
        }
        println!("Wi-Fi 配对 PIN {code}");
        let receiver = Arc::clone(&receiver);
        thread::Builder::new()
            .name("EsTab Wi-Fi".into())
            .spawn(move || run_wifi(endpoint, &receiver, &mut pairing))?;
    }
    for connection in listener.incoming() {
        if let Err(error) = receiver.receive_usb(connection?) {
            eprintln!("USB 会话已结束: {error}");
        }
    }
    Ok(())
}

fn run_wifi(endpoint: WifiEndpoint, receiver: &Receiver, pairing: &mut wifi::WifiPairing) {
    let mut handle = |connection: io::Result<TcpStream>| {
        if let Err(error) = connection.and_then(|stream| receiver.receive_wifi(stream, pairing)) {
            eprintln!("Wi-Fi 会话已结束: {error}");
        }
    };
    match endpoint {
        WifiEndpoint::Listener(listener) => {
            for connection in listener.incoming() {
                handle(connection);
            }
        }
        WifiEndpoint::Tablet(address) => loop {
            if let Ok(stream) = TcpStream::connect_timeout(&address, Duration::from_secs(1)) {
                handle(Ok(stream));
            }
            thread::sleep(Duration::from_millis(800));
        },
    }
}

struct Receiver {
    active: Mutex<()>,
    dry_run: bool,
    profiles: Profiles,
}

impl Receiver {
    fn claim(&self) -> io::Result<MutexGuard<'_, ()>> {
        self.active
            .try_lock()
            .map_err(|_| io::Error::other("已有平板连接，请先断开原连接"))
    }

    fn receive_usb(&self, stream: TcpStream) -> io::Result<()> {
        let _active = self.claim()?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        self.receive(stream, "USB", false)
    }

    fn receive_wifi(&self, stream: TcpStream, pairing: &mut wifi::WifiPairing) -> io::Result<()> {
        let (mut stream, first_pairing) = pairing.authenticate(stream, TIMEOUT)?;
        let _active = match self.claim() {
            Ok(guard) => guard,
            Err(error) => {
                stream.write_all(&[wifi::BUSY])?;
                stream.flush()?;
                return Err(error);
            }
        };
        pairing.finish(&mut stream, first_pairing)?;
        self.receive(stream, "Wi-Fi", true)
    }

    fn receive(
        &self,
        stream: impl Read + Write,
        transport: &str,
        heartbeat_reply: bool,
    ) -> io::Result<()> {
        let profiles = &self.profiles;
        let mut reader = BufReader::new(stream);
        let surface = Surface::read(&mut reader)?;
        println!(
            "已连接采样端，绘写区域 {} × {}（{transport}）",
            surface.width, surface.height
        );
        let mut session = Session::new(surface, self.dry_run)?;
        let mut pressed = None;
        let result = (|| {
            loop {
                match Packet::read(&mut reader) {
                    Ok(Packet::Heartbeat) => {
                        if heartbeat_reply {
                            reader.get_mut().write_all(&[wifi::HEARTBEAT_ACK])?;
                            reader.get_mut().flush()?;
                        }
                    }
                    Ok(Packet::Sample(sample)) => {
                        let held = sample.buttons & profiles.shortcut_button != 0;
                        if sample.in_range {
                            if pressed.replace(held) == Some(false) && held {
                                let app = windows::app_name(windows::foreground());
                                if let Some(chord) = profiles.shortcut_for(app.as_deref()) {
                                    println!(
                                        "快捷键 {:?} → {}",
                                        app.as_deref().unwrap_or("默认"),
                                        chord.text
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
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                    Err(error) => return Err(error),
                }
            }
        })();
        let reset = session.reset();
        println!("采样端已断开");
        result.and(reset)
    }
}

struct Session {
    state: PenState,
    device: Option<(PenDevice, ScreenMap)>,
    pressure_range: Option<(u16, u16)>,
}

impl Session {
    fn new(surface: Surface, dry_run: bool) -> io::Result<Self> {
        let device = if dry_run {
            None
        } else {
            Some((PenDevice::new()?, ScreenMap::primary(surface)))
        };
        Ok(Self {
            state: PenState::default(),
            device,
            pressure_range: None,
        })
    }

    fn send(&mut self, frame: PenFrame) -> io::Result<()> {
        if let Some((device, map)) = &self.device {
            return device.send(frame, map.point(frame.x, frame.y));
        }
        match frame.phase {
            Phase::Down => {
                self.pressure_range = Some((frame.pressure, frame.pressure));
                println!("Down {:?}", frame.tool);
            }
            Phase::Move => {
                if let Some((min, max)) = &mut self.pressure_range {
                    *min = (*min).min(frame.pressure);
                    *max = (*max).max(frame.pressure);
                }
            }
            Phase::Up => {
                if let Some((min, max)) = self.pressure_range.take() {
                    println!("Up {:?}  压感 {min}..{max}", frame.tool);
                }
            }
            Phase::Leave => println!("Leave {:?}", frame.tool),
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

fn argument(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason.into())
}
