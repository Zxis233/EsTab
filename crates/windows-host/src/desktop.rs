use crate::{
    adb,
    profile::{Config, ProfileStore, Profiles},
    receiver::{Event, Service, TargetMonitor, WifiTarget},
    storage,
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs, io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    #[default]
    Usb,
    Listen,
    Tablet,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub mode: Mode,
    pub pc_ip: String,
    pub tablet_ip: String,
    pub port: u16,
    pub usb_serial: Option<String>,
    pub target_monitor: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Usb,
            pc_ip: String::new(),
            tablet_ip: String::new(),
            port: 27183,
            usb_serial: None,
            target_monitor: None,
        }
    }
}

impl Settings {
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn usb_address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }

    pub(crate) fn wifi_target(&self) -> io::Result<Option<WifiTarget>> {
        let (text, label) = match self.mode {
            Mode::Usb => return Ok(None),
            Mode::Listen => (&self.pc_ip, "电脑"),
            Mode::Tablet => (&self.tablet_ip, "平板"),
        };
        let error = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("请输入{label}的有效局域网 IP 地址"),
            )
        };
        let ip = text.trim().parse::<IpAddr>().map_err(|_| error())?;
        if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
            return Err(error());
        }
        let address = SocketAddr::new(ip, self.port);
        Ok(Some(match self.mode {
            Mode::Listen => WifiTarget::Listen(address),
            Mode::Tablet => WifiTarget::Connect(address),
            Mode::Usb => unreachable!(),
        }))
    }
}

pub(crate) fn profile_path(override_path: Option<PathBuf>) -> io::Result<PathBuf> {
    let current = env::current_dir()?;
    if let Some(path) = override_path {
        return Ok(current.join(path));
    }
    let exe = env::current_exe()?;
    let folder = exe
        .parent()
        .ok_or_else(|| io::Error::other("找不到 EsTab 程序目录"))?;
    // The existing project profiles live next to dist, and portable installs may put them beside the executable.
    let project = folder
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("dist"))
        .then(|| folder.parent().map(|parent| parent.join("profiles.toml")))
        .flatten();
    [
        Some(folder.join("profiles.toml")),
        project,
        Some(current.join("profiles.toml")),
    ]
    .into_iter()
    .flatten()
    .find(|candidate| candidate.is_file())
    .map(Ok)
    .unwrap_or_else(|| Ok(storage::app_data()?.join("profiles.toml")))
}

pub(crate) enum Command {
    Discover,
    Start(Settings, Option<adb::Device>),
    Stop,
    RefreshPin,
    SaveTargetMonitor(Option<String>),
    Save(Config),
    Exit,
}

pub(crate) enum Notice {
    Devices(io::Result<Vec<adb::Device>>),
    Started(io::Result<Option<String>>),
    Event(Event),
    MonitorSaveFailed(io::Error),
    Saved(io::Result<()>),
    Stopped(Option<String>),
    Finished,
}

pub(crate) struct DesktopWorker {
    commands: mpsc::Sender<Command>,
    target_monitor: TargetMonitor,
    pub notices: mpsc::Receiver<Notice>,
    thread: Option<JoinHandle<()>>,
}

impl DesktopWorker {
    pub(crate) fn new(
        profile_path: PathBuf,
        initial: Profiles,
        settings_path: PathBuf,
        target: Option<String>,
        dry_run: bool,
    ) -> io::Result<Self> {
        let (commands, requests) = mpsc::channel();
        let (sender, notices) = mpsc::channel();
        let target_monitor = Arc::new(Mutex::new(target));
        let worker_target = Arc::clone(&target_monitor);
        let thread = thread::Builder::new()
            .name("EsTab 设置".into())
            .spawn(move || {
                run(
                    requests,
                    sender,
                    profile_path,
                    settings_path,
                    initial,
                    worker_target,
                    dry_run,
                );
            })?;
        Ok(Self {
            commands,
            target_monitor,
            notices,
            thread: Some(thread),
        })
    }

    pub(crate) fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub(crate) fn set_target_monitor(&self, target: Option<String>) {
        *self.target_monitor.lock().unwrap() = target.clone();
        self.send(Command::SaveTargetMonitor(target));
    }
}

impl Drop for DesktopWorker {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Exit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Running {
    service: Service,
    _forward: Option<adb::Forward>,
    events: mpsc::Receiver<Event>,
}

impl Running {
    fn start(
        settings: &Settings,
        device: Option<&adb::Device>,
        profiles: Arc<ProfileStore>,
        target_monitor: TargetMonitor,
        dry_run: bool,
    ) -> io::Result<Self> {
        let (service, events) = Service::start(
            settings.usb_address(),
            settings.wifi_target()?,
            dry_run,
            profiles,
            target_monitor,
        )?;
        let forward = match (settings.mode, device, dry_run) {
            (Mode::Usb, Some(device), false) => adb::Forward::open(device, settings.port)?,
            _ => None,
        };
        Ok(Self {
            service,
            _forward: forward,
            events,
        })
    }
}

fn run(
    commands: mpsc::Receiver<Command>,
    notices: mpsc::Sender<Notice>,
    profile_path: PathBuf,
    settings_path: PathBuf,
    initial: Profiles,
    target_monitor: TargetMonitor,
    dry_run: bool,
) {
    let profiles = Arc::new(ProfileStore::new(initial));
    let mut running: Option<Running> = None;
    loop {
        let mut workers_exited = false;
        if let Some(session) = &running {
            for _ in 0..64 {
                match session.events.try_recv() {
                    Ok(event) => {
                        let _ = notices.send(Notice::Event(event));
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        workers_exited = true;
                        break;
                    }
                }
            }
        }
        if workers_exited {
            drop(running.take());
            let _ = notices.send(Notice::Stopped(Some("接收器已退出".into())));
        }
        match commands.recv_timeout(Duration::from_millis(55)) {
            Ok(Command::Discover) => {
                let _ = notices.send(Notice::Devices(adb::devices()));
            }
            Ok(Command::Start(settings, device)) if running.is_none() => {
                let result = Running::start(
                    &settings,
                    device.as_ref(),
                    Arc::clone(&profiles),
                    Arc::clone(&target_monitor),
                    dry_run,
                )
                .map(|session| {
                    running = Some(session);
                    if dry_run {
                        None
                    } else {
                        storage::write_toml(&settings_path, &settings)
                            .err()
                            .map(|error| {
                                format!("连接设置未能保存到 {} · {error}", settings_path.display())
                            })
                    }
                });
                let _ = notices.send(Notice::Started(result));
            }
            Ok(Command::Stop) => {
                drop(running.take());
                let _ = notices.send(Notice::Stopped(None));
            }
            Ok(Command::RefreshPin) => {
                if let Some(session) = &running {
                    session.service.refresh_pin();
                }
            }
            Ok(Command::SaveTargetMonitor(target)) => {
                if !dry_run {
                    let result = Settings::load(&settings_path).and_then(|mut saved| {
                        saved.target_monitor = target;
                        storage::write_toml(&settings_path, &saved)
                    });
                    if let Err(error) = result {
                        let _ = notices.send(Notice::MonitorSaveFailed(error));
                    }
                }
            }
            Ok(Command::Save(config)) => {
                let result = Profiles::from_config(&config).and_then(|mappings| {
                    storage::write_toml(&profile_path, &config)?;
                    profiles.replace(mappings);
                    Ok(())
                });
                let _ = notices.send(Notice::Saved(result));
            }
            Ok(Command::Exit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Command::Start(_, _)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    drop(running);
    let _ = notices.send(Notice::Finished);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_a_screen_saves_it_without_starting_the_receiver() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("desktop.toml");
        let initial = Settings {
            mode: Mode::Listen,
            pc_ip: "192.0.2.2".into(),
            port: 27184,
            ..Settings::default()
        };
        storage::write_toml(&path, &initial).unwrap();
        let worker = DesktopWorker::new(
            folder.path().join("profiles.toml"),
            Profiles::load(None).unwrap(),
            path.clone(),
            initial.target_monitor,
            false,
        )
        .unwrap();
        let selected = Some(r"\\?\DISPLAY#ABC".to_owned());
        worker.set_target_monitor(selected.clone());
        drop(worker);

        let stored = Settings::load(&path).unwrap();
        assert_eq!(stored.target_monitor, selected);
        assert_eq!(stored.mode, initial.mode);
        assert_eq!(stored.pc_ip, initial.pc_ip);
        assert_eq!(stored.port, initial.port);
    }
}
