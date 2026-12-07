use crate::{
    demo,
    profile::{ProfileStore, Profiles},
    receiver::{LOCAL, Service, TIMEOUT, WifiTarget},
    windows,
};
use estab_protocol::{Packet, SECONDARY, Surface};
use std::{
    env,
    io::{self, Write},
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    sync::Arc,
    thread,
};

pub fn run() -> io::Result<()> {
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
                    Some(WifiTarget::Listen(vec![endpoint]))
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
        let profiles = Arc::new(ProfileStore::new(Profiles::load(profiles.as_deref())?));
        let (_service, events) = Service::start(
            Some(address),
            wifi_target,
            dry_run,
            profiles,
            Default::default(),
        )?;
        for event in events {
            event.print();
        }
        Ok(())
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

fn argument(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason.into())
}
