use crate::{
    adb,
    network::{self, AddressKey, LocalAddress},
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

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub(crate) enum ListenAddresses {
    Selected { addresses: Vec<AddressKey> },
    AllIpv4,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub mode: Mode,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pc_ip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listen_addresses: Option<ListenAddresses>,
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
            listen_addresses: None,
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

    pub(crate) fn select_listen_addresses(&mut self, choices: ListenAddresses) {
        self.listen_addresses = Some(choices);
        self.pc_ip.clear();
    }

    pub(crate) fn refresh_listen_addresses(&mut self, available: &[LocalAddress]) {
        match &mut self.listen_addresses {
            None => {
                let previous = self.pc_ip.trim();
                let chosen = if previous.is_empty() {
                    match available {
                        [only] => Some(only),
                        _ => None,
                    }
                } else {
                    previous
                        .parse::<Ipv4Addr>()
                        .ok()
                        .and_then(|ip| available.iter().find(|entry| entry.key.ip == ip))
                };
                if let Some(chosen) = chosen {
                    self.select_listen_addresses(ListenAddresses::Selected {
                        addresses: vec![chosen.key.clone()],
                    });
                }
            }
            Some(ListenAddresses::Selected { addresses }) => {
                // Follow a changed IP only when the saved and current choices on its adapter are unique.
                for index in 0..addresses.len() {
                    let saved = &addresses[index];
                    if available.iter().any(|entry| &entry.key == saved)
                        || addresses
                            .iter()
                            .filter(|key| key.interface == saved.interface)
                            .count()
                            != 1
                    {
                        continue;
                    }
                    let mut candidates = available
                        .iter()
                        .filter(|entry| entry.key.interface == saved.interface);
                    if let (Some(only), None) = (candidates.next(), candidates.next()) {
                        addresses[index] = only.key.clone();
                    }
                }
            }
            Some(ListenAddresses::AllIpv4) => {}
        }
    }

    fn wifi_target(&self, available: &[LocalAddress]) -> io::Result<Option<WifiTarget>> {
        let bad_input = |message: &str| io::Error::new(io::ErrorKind::InvalidInput, message);
        match self.mode {
            Mode::Usb => Ok(None),
            Mode::Listen => {
                let selected = match &self.listen_addresses {
                    Some(ListenAddresses::AllIpv4) => {
                        return Ok(Some(WifiTarget::Listen(vec![SocketAddr::from((
                            Ipv4Addr::UNSPECIFIED,
                            self.port,
                        ))])));
                    }
                    Some(ListenAddresses::Selected { addresses }) if !addresses.is_empty() => {
                        addresses
                    }
                    _ => return Err(bad_input("请先选择本机监听地址")),
                };
                let mut sockets = Vec::with_capacity(selected.len());
                for key in selected {
                    if !available.iter().any(|entry| &entry.key == key) {
                        return Err(bad_input(&format!(
                            "监听地址 {} 已不可用，请重新选择",
                            key.ip
                        )));
                    }
                    let address = SocketAddr::from((key.ip, self.port));
                    if !sockets.contains(&address) {
                        sockets.push(address);
                    }
                }
                Ok(Some(WifiTarget::Listen(sockets)))
            }
            Mode::Tablet => {
                let ip = self
                    .tablet_ip
                    .trim()
                    .parse::<IpAddr>()
                    .ok()
                    .filter(|ip| !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast()))
                    .ok_or_else(|| bad_input("请输入平板的有效局域网 IP 地址"))?;
                Ok(Some(WifiTarget::Connect(SocketAddr::new(ip, self.port))))
            }
        }
    }

    fn uses_wildcard(&self) -> bool {
        self.mode == Mode::Listen && self.listen_addresses == Some(ListenAddresses::AllIpv4)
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
    DiscoverAddresses,
    Start(Settings, Option<adb::Device>),
    Stop,
    RefreshPin,
    SaveTargetMonitor(Option<String>),
    SaveListenAddresses(ListenAddresses),
    Save(Config),
    Exit,
}

pub(crate) enum Notice {
    Devices(io::Result<Vec<adb::Device>>),
    Addresses(io::Result<Vec<LocalAddress>>),
    Started(io::Result<Option<String>>),
    Event(Event),
    MonitorSaveFailed(io::Error),
    ListenAddressesSaveFailed(io::Error),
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
        available: &[LocalAddress],
        device: Option<&adb::Device>,
        profiles: Arc<ProfileStore>,
        target_monitor: TargetMonitor,
        dry_run: bool,
    ) -> io::Result<Self> {
        let usb_address = (!settings.uses_wildcard()).then(|| settings.usb_address());
        let (service, events) = Service::start(
            usb_address,
            settings.wifi_target(available)?,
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
            Ok(Command::DiscoverAddresses) => {
                let _ = notices.send(Notice::Addresses(network::physical_ipv4_addresses()));
            }
            Ok(Command::Start(mut settings, device)) if running.is_none() => {
                let result = (|| {
                    let mut available = Vec::new();
                    if settings.mode == Mode::Listen {
                        match network::physical_ipv4_addresses() {
                            Ok(entries) => {
                                settings.refresh_listen_addresses(&entries);
                                let _ = notices.send(Notice::Addresses(Ok(entries.clone())));
                                available = entries;
                            }
                            Err(error) if settings.uses_wildcard() => {
                                let _ = notices.send(Notice::Addresses(Err(error)));
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Running::start(
                        &settings,
                        &available,
                        device.as_ref(),
                        Arc::clone(&profiles),
                        Arc::clone(&target_monitor),
                        dry_run,
                    )
                })()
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
            Ok(Command::SaveListenAddresses(choices)) => {
                if !dry_run {
                    let result = Settings::load(&settings_path).and_then(|mut saved| {
                        saved.select_listen_addresses(choices);
                        storage::write_toml(&settings_path, &saved)
                    });
                    if let Err(error) = result {
                        let _ = notices.send(Notice::ListenAddressesSaveFailed(error));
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

    fn local(interface: &str, ip: &str) -> LocalAddress {
        LocalAddress {
            key: AddressKey {
                interface: interface.into(),
                ip: ip.parse().unwrap(),
            },
            name: interface.into(),
        }
    }

    #[test]
    fn restores_legacy_address_and_follows_only_an_unambiguous_ip_change() {
        let original = local("Ethernet", "192.0.2.2");
        let other = local("Wi-Fi", "198.51.100.2");
        let changed = local("Ethernet", "192.0.2.3");
        let alias = local("Ethernet", "192.0.2.4");
        let mut settings = Settings {
            mode: Mode::Listen,
            pc_ip: original.key.ip.to_string(),
            ..Settings::default()
        };
        settings.refresh_listen_addresses(&[original.clone(), other.clone()]);
        assert_eq!(
            settings.listen_addresses,
            Some(ListenAddresses::Selected {
                addresses: vec![original.key]
            })
        );
        settings.refresh_listen_addresses(&[changed.clone(), alias.clone()]);
        assert!(settings.wifi_target(&[changed.clone(), alias]).is_err());

        settings.refresh_listen_addresses(&[changed.clone(), other.clone()]);
        let Some(WifiTarget::Listen(targets)) = settings
            .wifi_target(&[changed.clone(), other.clone()])
            .unwrap()
        else {
            panic!("expected a Wi-Fi listener");
        };
        assert_eq!(
            targets,
            vec![SocketAddr::from((changed.key.ip, settings.port))]
        );
        settings.select_listen_addresses(ListenAddresses::Selected {
            addresses: vec![changed.key.clone(), other.key.clone()],
        });
        let Some(WifiTarget::Listen(targets)) = settings
            .wifi_target(&[changed.clone(), other.clone()])
            .unwrap()
        else {
            panic!("expected Wi-Fi listeners");
        };
        assert_eq!(
            targets,
            vec![
                SocketAddr::from((changed.key.ip, settings.port)),
                SocketAddr::from((other.key.ip, settings.port)),
            ]
        );
        assert!(settings.wifi_target(&[changed]).is_err());
    }

    #[test]
    fn saves_explicit_wildcard_independently_of_the_available_adapters() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("desktop.toml");
        let settings = Settings {
            mode: Mode::Listen,
            port: 27184,
            ..Settings::default()
        };
        storage::write_toml(&path, &settings).unwrap();
        let worker = DesktopWorker::new(
            folder.path().join("profiles.toml"),
            Profiles::load(None).unwrap(),
            path.clone(),
            None,
            false,
        )
        .unwrap();
        worker.send(Command::SaveListenAddresses(ListenAddresses::AllIpv4));
        drop(worker);

        let saved = Settings::load(&path).unwrap();
        assert!(saved.uses_wildcard());
        let Some(WifiTarget::Listen(targets)) = saved.wifi_target(&[]).unwrap() else {
            panic!("expected a single wildcard listener");
        };
        assert_eq!(targets, vec!["0.0.0.0:27184".parse().unwrap()]);
    }
}
