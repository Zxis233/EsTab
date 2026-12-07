mod addresses;
mod icon;
mod theme;
mod widgets;

use crate::{
    adb,
    desktop::{self, Command, DesktopWorker, Mode, Notice, Settings},
    network::LocalAddress,
    profile::{Button, Chord, Config, Profiles},
    receiver::{Event, WifiTarget},
    storage, windows,
};
use icon::{CALLBACK, Icon, MENU_EXIT, MENU_SHOW, MENU_TOGGLE};
use std::{
    cell::RefCell,
    env, io,
    net::SocketAddr,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use widgets::*;
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, RECT,
        WPARAM,
    },
    Graphics::Gdi::HDC,
    System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::{
        Controls::{
            DRAWITEMSTRUCT, MEASUREITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, ODT_COMBOBOX,
            ODT_LISTBOX,
        },
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        Input::KeyboardAndMouse::{GetFocus, VK_ESCAPE, VK_RETURN},
        WindowsAndMessaging::*,
    },
};

const CLASS: &str = "EsTabTraySettings";
const SHOW_WINDOW: u32 = WM_APP + 11;
const ADDRESS_FOCUS_CHANGED: u32 = WM_APP + 12;
const TIMER: usize = 1;
const STYLE: u32 = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;

thread_local! {
    static CURRENT: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn run() {
    theme::init();
    if let Err(error) = run_window() {
        message(null_mut(), &error.to_string());
    }
}

fn run_window() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let mut profile_override = None;
    let mut dry_run = false;
    while let Some(option) = args.next() {
        if option == "--profiles" {
            profile_override = Some(PathBuf::from(
                args.next()
                    .ok_or_else(|| io::Error::other("缺少配置文件路径"))?,
            ));
        } else if option == "--dry-run" {
            dry_run = true;
        } else {
            return Err(io::Error::other(
                "可选参数为 --profiles 文件路径 和 --dry-run",
            ));
        }
    }

    windows::init_dpi()?;
    let mutex_name = wide("Local\\EsTab.Tray.0");
    let handle = unsafe { CreateMutexW(null_mut(), 0, mutex_name.as_ptr()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let already_open = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _instance = Instance(handle);
    let class_name = wide(CLASS);
    if already_open {
        let running = unsafe { FindWindowW(class_name.as_ptr(), null_mut()) };
        if !running.is_null() {
            unsafe { PostMessageW(running, SHOW_WINDOW, 0, 0) };
        }
        return Ok(());
    }

    let settings_path = storage::app_data()?.join("desktop.toml");
    let settings = Settings::load(&settings_path)?;
    let profile_path = desktop::profile_path(profile_override)?;
    let config = Config::load(profile_path.is_file().then_some(Path::new(&profile_path)))?;
    let profiles = Profiles::from_config(&config)?;
    let worker = DesktopWorker::new(
        profile_path.clone(),
        profiles,
        settings_path,
        settings.target_monitor.clone(),
        dry_run,
    )?;

    let instance = unsafe { GetModuleHandleW(null_mut()) };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        lpszClassName: class_name.as_ptr(),
        ..WNDCLASSW::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(io::Error::last_os_error());
    }

    let dpi = unsafe { GetDpiForSystem() }.max(96);
    let title = if dry_run {
        "EsTab 设置 · 模拟测试"
    } else {
        "EsTab 设置"
    };
    let window = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            wide(title).as_ptr(),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            scaled(783, dpi),
            scaled(704, dpi),
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error());
    }
    theme::window(window);

    let ui = match Widgets::new(window, instance) {
        Ok(widgets) => widgets,
        Err(error) => {
            unsafe { DestroyWindow(window) };
            return Err(error);
        }
    };
    let mut app = App::new(
        window,
        ui,
        Icon::new(window, instance),
        worker,
        config,
        settings,
        dry_run,
    );
    app.init(&profile_path);
    app.icon.add();
    CURRENT.with(|slot| slot.replace(Some(app)));
    unsafe {
        SetTimer(window, TIMER, 100, None);
        ShowWindow(window, SW_SHOWNORMAL);
    }
    let result = loop {
        let mut msg = MSG::default();
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            0 => break Ok(()),
            -1 => break Err(io::Error::last_os_error()),
            _ => unsafe {
                if msg.message == WM_KEYDOWN
                    && matches!(msg.wParam as u16, VK_ESCAPE | VK_RETURN)
                    && msg.hwnd == GetDlgItem(window, ADDRESS_LIST)
                {
                    SendMessageW(window, WM_COMMAND, LISTEN_ADDRESSES as usize, 0);
                } else if IsDialogMessageW(window, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            },
        }
    };
    CURRENT.with(|slot| slot.replace(None));
    result
}

struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Phase {
    Stopped,
    Starting,
    Waiting,
    Pairing,
    Connected,
    Stopping,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Stopped => "已停止",
            Self::Starting => "正在启动",
            Self::Waiting => "等待平板连接",
            Self::Pairing => "正在验证配对",
            Self::Connected => "平板已连接",
            Self::Stopping => "正在停止",
        }
    }

    fn can_toggle(self) -> bool {
        !matches!(self, Self::Starting | Self::Stopping)
    }
}

struct App {
    window: HWND,
    ui: Widgets,
    icon: Icon,
    worker: DesktopWorker,
    config: Config,
    settings: Settings,
    devices: Vec<adb::Device>,
    addresses: Vec<LocalAddress>,
    listen_endpoints: Vec<SocketAddr>,
    monitors: Vec<windows::Monitor>,
    phase: Phase,
    pin: Option<String>,
    discovering: bool,
    discovering_addresses: bool,
    saving: bool,
    exiting: bool,
    dry_run: bool,
}

impl App {
    fn new(
        window: HWND,
        ui: Widgets,
        icon: Icon,
        worker: DesktopWorker,
        config: Config,
        settings: Settings,
        dry_run: bool,
    ) -> Self {
        Self {
            window,
            ui,
            icon,
            worker,
            config,
            settings,
            dry_run,
            devices: Vec::new(),
            addresses: Vec::new(),
            listen_endpoints: Vec::new(),
            monitors: Vec::new(),
            phase: Phase::Stopped,
            pin: None,
            discovering: false,
            discovering_addresses: false,
            saving: false,
            exiting: false,
        }
    }

    fn init(&mut self, profile_path: &Path) {
        self.ui.set(PORT, &self.settings.port.to_string());
        self.ui
            .set(FILE, &format!("配置文件  {}", profile_path.display()));
        self.ui.set(
            DEFAULT,
            self.config.default_shortcut.as_deref().unwrap_or_default(),
        );
        self.ui.combo_pick(
            ERASER,
            usize::from(self.config.eraser_button == Button::Secondary),
        );
        self.ui.combo_pick(
            MODE,
            match self.settings.mode {
                Mode::Usb => 0,
                Mode::Listen => 1,
                Mode::Tablet => 2,
            },
        );
        self.update_devices(Vec::new());
        self.refresh_monitors();
        self.show_mode();
        self.refresh_rules(None);
        if self.settings.mode == Mode::Usb && !self.dry_run {
            self.discover();
        }
    }

    fn toggle_label(&self) -> &'static str {
        match self.phase {
            Phase::Stopped => "启动接收器",
            Phase::Starting => "正在启动…",
            Phase::Stopping => "正在停止…",
            _ => "停止接收器",
        }
    }

    fn refresh(&mut self) {
        let stopped = self.phase == Phase::Stopped && !self.exiting;
        let usb = self.settings.mode == Mode::Usb;
        let listen = self.settings.mode == Mode::Listen;
        let can_copy = listen && self.phase != Phase::Stopping && !self.listen_endpoints.is_empty();
        self.ui.set(STATE, self.phase.label());
        self.ui.set(TOGGLE, self.toggle_label());
        for control in [MODE, PORT, PEER, DEVICES, LISTEN_ADDRESSES] {
            self.ui.enabled(control, stopped);
        }
        self.ui
            .enabled(TOGGLE, self.phase.can_toggle() && !self.exiting);
        self.ui.enabled(TARGET, !self.exiting);
        self.ui.enabled(
            DISCOVER,
            can_copy
                || (stopped
                    && if listen {
                        !self.discovering_addresses
                    } else {
                        !self.discovering
                    }),
        );
        self.ui.set(
            DISCOVER,
            if can_copy {
                "复制 IP"
            } else if listen {
                if self.discovering_addresses {
                    "正在刷新…"
                } else {
                    "刷新地址"
                }
            } else if self.discovering {
                "正在查找…"
            } else {
                "刷新设备"
            },
        );
        self.ui.visible(PEER, self.settings.mode == Mode::Tablet);
        self.ui.visible(LISTEN_ADDRESSES, listen);
        if listen {
            self.ui.set(LISTEN_ADDRESSES, &self.address_caption());
        }
        self.ui.visible(DEVICES, usb);
        self.ui.visible(DISCOVER, usb || listen);
        let wifi_running = !usb
            && matches!(
                self.phase,
                Phase::Waiting | Phase::Pairing | Phase::Connected
            );
        for control in [PIN_LABEL, PIN, NEW_PIN] {
            self.ui.visible(control, !usb);
        }
        self.ui
            .enabled(NEW_PIN, self.phase == Phase::Waiting && !self.exiting);
        self.ui.set(
            PIN,
            if wifi_running {
                self.pin.as_deref().unwrap_or_default()
            } else {
                ""
            },
        );
        self.ui.visible(USB_HINT, usb);
        if usb {
            let hint = if self.dry_run {
                "模拟测试已开启，接收数据时会显示状态。"
            } else if self.selected_device().is_some() {
                "启动时会为选中的平板设置 ADB 转发。"
            } else {
                "选择已授权的平板设置转发，也可仅启动本机监听。"
            };
            self.ui.set(USB_HINT, hint);
        }
        for control in [ERASER, SWAP, DEFAULT, APP, KEY, ADD, REMOVE, SAVE] {
            self.ui.enabled(control, !self.saving && !self.exiting);
        }
        self.icon.update(self.phase.label());
    }

    fn show_mode(&mut self) {
        let (label, text) = match self.settings.mode {
            Mode::Usb => ("ADB 设备", ""),
            Mode::Listen => ("监听地址", ""),
            Mode::Tablet => ("平板局域网 IP", self.settings.tablet_ip.as_str()),
        };
        self.ui.set(PEER_LABEL, label);
        self.ui.set(PEER, text);
        self.refresh();
        if self.settings.mode == Mode::Listen {
            self.discover_addresses();
        }
    }

    fn remember_tablet_address(&mut self) {
        if self.settings.mode == Mode::Tablet {
            self.settings.tablet_ip = self.ui.text(PEER).trim().to_owned();
        }
    }

    fn change_mode(&mut self) {
        self.close_address_list(false);
        self.remember_tablet_address();
        self.settings.mode = match self.ui.combo_index(MODE) {
            1 => Mode::Listen,
            2 => Mode::Tablet,
            _ => Mode::Usb,
        };
        self.show_mode();
        if self.settings.mode == Mode::Usb && self.devices.is_empty() && !self.dry_run {
            self.discover();
        }
    }

    fn selected_device(&self) -> Option<&adb::Device> {
        self.ui
            .combo_index(DEVICES)
            .checked_sub(1)
            .and_then(|index| self.devices.get(index))
    }

    fn update_devices(&mut self, devices: Vec<adb::Device>) {
        let remembered = self
            .selected_device()
            .map(|device| device.serial.clone())
            .or_else(|| self.settings.usb_serial.clone());
        self.devices = devices;
        self.ui.combo_reset(DEVICES);
        self.ui.combo_push(DEVICES, "仅监听本机 · 已转发或模拟");
        let mut selected = 0;
        for (index, device) in self.devices.iter().enumerate() {
            self.ui.combo_push(DEVICES, &device.description);
            if remembered.as_deref() == Some(device.serial.as_str()) {
                selected = index + 1;
            }
        }
        self.ui.combo_pick(DEVICES, selected);
    }

    fn discover(&mut self) {
        if !self.discovering {
            self.discovering = true;
            self.worker.send(Command::Discover);
            self.refresh();
        }
    }

    fn refresh_monitors(&mut self) {
        match windows::monitors() {
            Ok(monitors) => self.monitors = monitors,
            Err(error) => self
                .ui
                .set(FEEDBACK, &format!("无法读取屏幕列表 · {error}")),
        }
        self.ui.combo_reset(TARGET);
        self.ui.combo_push(TARGET, "跟随 Windows 主屏");
        for monitor in &self.monitors {
            self.ui.combo_push(TARGET, &monitor.label());
        }
        let selected = self.settings.target_monitor.as_deref().map_or(0, |id| {
            if let Some(index) = self
                .monitors
                .iter()
                .position(|item| item.id.eq_ignore_ascii_case(id))
            {
                index + 1
            } else {
                self.ui.combo_push(TARGET, "已选屏幕不可用 · 暂用主屏");
                self.monitors.len() + 1
            }
        });
        self.ui.combo_pick(TARGET, selected);
    }

    fn change_target(&mut self) {
        if self.exiting {
            return;
        }
        let index = self.ui.combo_index(TARGET);
        let target = if index == 0 {
            None
        } else if let Some(monitor) = self.monitors.get(index - 1) {
            Some(monitor.id.clone())
        } else {
            return;
        };
        if self.settings.target_monitor == target {
            return;
        }
        self.settings.target_monitor = target.clone();
        self.worker.set_target_monitor(target);
        self.ui.set(FEEDBACK, "目标屏幕将在平板下次连接时生效。");
    }

    fn toggle_receiver(&mut self) {
        if !self.phase.can_toggle() || self.exiting {
            return;
        }
        if self.phase != Phase::Stopped {
            self.phase = Phase::Stopping;
            self.ui.set(DETAIL, "正在结束当前笔画并关闭连接。");
            self.worker.send(Command::Stop);
        } else {
            self.close_address_list(false);
            self.remember_tablet_address();
            let Some(port) = self
                .ui
                .text(PORT)
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
            else {
                self.ui.set(DETAIL, "端口需要是 1 到 65535 之间的整数。");
                self.show();
                return;
            };
            self.settings.port = port;
            let device = (self.settings.mode == Mode::Usb)
                .then(|| self.selected_device().cloned())
                .flatten();
            if self.settings.mode == Mode::Usb {
                self.settings.usb_serial = device.as_ref().map(|device| device.serial.clone());
            }
            self.phase = Phase::Starting;
            self.ui.set(DETAIL, "正在准备接收器。");
            self.worker
                .send(Command::Start(self.settings.clone(), device));
        }
        self.refresh();
    }

    fn refresh_rules(&self, selected: Option<usize>) {
        self.ui.list_set(
            self.config
                .shortcuts
                .iter()
                .map(|(app, chord)| format!("{app}\t{chord}")),
            selected,
        );
    }

    fn select_rule(&self) {
        if let Some((app, key)) = self
            .ui
            .list_index()
            .and_then(|index| self.config.shortcuts.iter().nth(index))
        {
            self.ui.set(APP, app);
            self.ui.set(KEY, key);
        }
    }

    fn edit_rule(&mut self) {
        let typed = self.ui.text(APP);
        let app = Path::new(typed.trim())
            .file_name()
            .and_then(|name| name.to_str());
        let Some(app) = app.filter(|name| name.to_ascii_lowercase().ends_with(".exe")) else {
            self.ui
                .set(FEEDBACK, "请输入 Windows 程序名，例如 photoshop.exe。");
            return;
        };
        let chord = self.ui.text(KEY).trim().to_owned();
        if let Err(error) = Chord::parse(&chord) {
            self.ui
                .set(FEEDBACK, &format!("{error}。可输入 Ctrl+Z 或 PageDown。"));
            return;
        }
        self.config
            .shortcuts
            .retain(|name, _| !name.eq_ignore_ascii_case(app));
        self.config.shortcuts.insert(app.to_owned(), chord);
        let selected = self.config.shortcuts.keys().position(|name| name == app);
        self.refresh_rules(selected);
        self.ui
            .set(FEEDBACK, "已编辑应用规则。保存侧键设置后生效。");
    }

    fn remove_rule(&mut self) {
        if let Some(app) = self
            .ui
            .list_index()
            .and_then(|index| self.config.shortcuts.keys().nth(index))
            .cloned()
        {
            self.config.shortcuts.remove(&app);
            self.refresh_rules(None);
            self.ui.set(APP, "");
            self.ui.set(KEY, "");
            self.ui
                .set(FEEDBACK, "已移除应用规则。保存侧键设置后生效。");
        }
    }

    fn save_profiles(&mut self) {
        if self.saving || self.exiting {
            return;
        }
        self.config.eraser_button = if self.ui.combo_index(ERASER) == 0 {
            Button::Primary
        } else {
            Button::Secondary
        };
        let default = self.ui.text(DEFAULT).trim().to_owned();
        self.config.default_shortcut = (!default.is_empty()).then_some(default);
        if let Err(error) = Profiles::from_config(&self.config) {
            self.ui.set(FEEDBACK, &error.to_string());
            return;
        }
        self.saving = true;
        self.ui.set(FEEDBACK, "正在保存侧键设置。");
        self.worker.send(Command::Save(self.config.clone()));
        self.refresh();
    }

    fn show(&mut self) {
        self.refresh_monitors();
        unsafe {
            ShowWindow(
                self.window,
                if IsIconic(self.window) == 0 {
                    SW_SHOW
                } else {
                    SW_RESTORE
                },
            );
            SetForegroundWindow(self.window);
        }
    }

    fn exit(&mut self) {
        if !self.exiting {
            self.close_address_list(false);
            self.exiting = true;
            self.phase = Phase::Stopping;
            self.ui.set(DETAIL, "正在退出并结束当前笔画。");
            self.worker.send(Command::Exit);
            self.refresh();
        }
    }

    fn poll(&mut self) {
        while let Ok(notice) = self.worker.notices.try_recv() {
            match notice {
                Notice::Devices(result) => {
                    self.discovering = false;
                    match result {
                        Ok(devices) => {
                            let count = devices.len();
                            self.update_devices(devices);
                            if self.phase == Phase::Stopped && self.settings.mode == Mode::Usb {
                                let status = match count {
                                    0 => "暂时没有已授权的 ADB 设备。连线并授权后可刷新。",
                                    _ => "请选择要连接的平板，然后启动接收器。",
                                };
                                self.ui.set(DETAIL, status);
                            }
                        }
                        Err(error) => self.ui.set(DETAIL, &error.to_string()),
                    }
                }
                Notice::Addresses(result) => self.addresses_discovered(result),
                Notice::Started(result) => match result {
                    Ok(warning) => {
                        self.phase = Phase::Waiting;
                        if let Some(warning) = warning {
                            self.ui.set(FEEDBACK, &warning);
                        }
                    }
                    Err(error) => {
                        self.phase = Phase::Stopped;
                        self.listen_endpoints.clear();
                        self.pin = None;
                        self.ui.set(DETAIL, &format!("启动失败 · {error}"));
                    }
                },
                Notice::Event(event) => self.handle_event(event),
                Notice::MonitorSaveFailed(error) => {
                    self.ui
                        .set(FEEDBACK, &format!("目标屏幕未能保存 · {error}"));
                }
                Notice::ListenAddressesSaveFailed(error) => self
                    .ui
                    .set(FEEDBACK, &format!("监听地址未能保存 · {error}")),
                Notice::Saved(result) => {
                    self.saving = false;
                    match result {
                        Ok(()) => self
                            .ui
                            .set(FEEDBACK, "已保存。当前笔画和按住的侧键结束后应用新设置。"),
                        Err(error) => self.ui.set(FEEDBACK, &format!("保存失败 · {error}")),
                    }
                }
                Notice::Stopped(message) => {
                    self.phase = Phase::Stopped;
                    self.listen_endpoints.clear();
                    self.pin = None;
                    self.ui
                        .set(DETAIL, message.as_deref().unwrap_or("接收器已停止。"));
                }
                Notice::Finished => {
                    self.icon.remove();
                    unsafe { DestroyWindow(self.window) };
                    return;
                }
            }
            self.refresh();
        }
    }

    fn handle_event(&mut self, event: Event) {
        if self.exiting || self.phase == Phase::Stopping {
            return;
        }
        match event {
            Event::Listening(address, _) => {
                self.ui.set(DETAIL, &format!("等待连接 · 本机 {address}"));
            }
            Event::WifiTarget(WifiTarget::Listen(addresses)) => {
                self.listen_endpoints = addresses;
                self.show_wifi_listeners();
            }
            Event::WifiTarget(WifiTarget::Connect(address)) => self.ui.set(
                DETAIL,
                &format!("正在等待 {address} · 请在平板选择「Wi-Fi 等待电脑」"),
            ),
            Event::Pin(pin) => self.pin = Some(pin),
            Event::PinUsed => self.pin = None,
            Event::Pairing if self.phase == Phase::Waiting => self.phase = Phase::Pairing,
            Event::Connected(transport, peer, surface, display) => {
                self.phase = Phase::Connected;
                let peer = peer
                    .map(|peer| format!(" · {}", peer.ip()))
                    .unwrap_or_default();
                let area = display.map_or_else(
                    || format!("绘写区域 {} × {}", surface.width, surface.height),
                    |label| format!("目标屏幕 · {label}"),
                );
                self.ui.set(
                    DETAIL,
                    &format!("{} 已连接{peer} · {area}", transport.label()),
                );
            }
            Event::Disconnected => {
                self.phase = Phase::Waiting;
                if self.listen_endpoints.is_empty() {
                    self.ui.set(DETAIL, "平板已断开，等待重新连接。");
                } else {
                    self.show_wifi_listeners();
                }
            }
            Event::Problem(transport, error) if self.phase != Phase::Connected => {
                self.phase = Phase::Waiting;
                self.ui
                    .set(DETAIL, &format!("{} · {error}", transport.label()));
            }
            _ => {}
        }
    }

    fn command(&mut self, id: i32, notification: u32) {
        if id == MODE && notification == CBN_SELCHANGE {
            self.change_mode();
        } else if id == TARGET && notification == CBN_SELCHANGE {
            self.change_target();
        } else if id == TARGET && notification == CBN_DROPDOWN {
            self.refresh_monitors();
        } else if id == RULES && notification == LBN_SELCHANGE {
            self.select_rule();
        } else if id == ADDRESS_LIST && notification == LBN_SELCHANGE {
            self.address_check_changed();
        } else if id == ADDRESS_LIST && notification == LBN_KILLFOCUS {
            // The next control has received focus by the time this posted message runs.
            unsafe { PostMessageW(self.window, ADDRESS_FOCUS_CHANGED, 0, 0) };
        } else if notification == BN_CLICKED {
            match id {
                TOGGLE => self.toggle_receiver(),
                LISTEN_ADDRESSES => self.toggle_address_list(),
                DISCOVER if self.settings.mode == Mode::Listen => {
                    if self.phase == Phase::Stopped {
                        self.discover_addresses();
                    } else if self.phase != Phase::Stopping {
                        self.copy_wifi_address();
                    }
                }
                DISCOVER => self.discover(),
                ADD => self.edit_rule(),
                REMOVE => self.remove_rule(),
                SAVE => self.save_profiles(),
                SWAP => {
                    let current = self.ui.combo_index(ERASER);
                    self.ui.combo_pick(ERASER, usize::from(current == 0));
                    self.save_profiles();
                }
                NEW_PIN if self.phase == Phase::Waiting && self.settings.mode != Mode::Usb => {
                    self.worker.send(Command::RefreshPin);
                }
                _ => {}
            }
        }
    }

    fn tray_action(&mut self, event: u32) {
        match event {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_USER | 0x401 => self.show(),
            WM_CONTEXTMENU | WM_RBUTTONUP => {
                let choice = self.icon.menu(
                    self.phase.label(),
                    self.toggle_label(),
                    self.phase.can_toggle() && !self.exiting,
                );
                match choice {
                    MENU_SHOW => self.show(),
                    MENU_TOGGLE => self.toggle_receiver(),
                    MENU_EXIT => self.exit(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn message(parent: HWND, text: &str) {
    unsafe {
        MessageBoxW(
            parent,
            wide(text).as_ptr(),
            wide("EsTab").as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_DESTROY => {
            unsafe {
                KillTimer(hwnd, TIMER);
                PostQuitMessage(0);
            }
            return 0;
        }
        WM_GETMINMAXINFO => {
            Widgets::min_track(hwnd, unsafe { &mut *(l as *mut MINMAXINFO) });
            return 0;
        }
        WM_ERASEBKGND => return theme::erase(hwnd, w as HDC),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return theme::control_colors(message, w as HDC, l as HWND);
        }
        WM_MEASUREITEM if l != 0 => {
            let item = unsafe { &mut *(l as *mut MEASUREITEMSTRUCT) };
            if matches!(item.CtlType, ODT_COMBOBOX | ODT_LISTBOX) {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                item.itemHeight = scaled(COMBO_ITEM_HEIGHT, dpi) as u32;
                return 1;
            }
        }
        WM_DRAWITEM if l != 0 => {
            let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
            if matches!(item.CtlType, ODT_COMBOBOX | ODT_LISTBOX) {
                theme::choice_item(item);
                return 1;
            }
        }
        WM_NOTIFY if l != 0 => {
            let notice = unsafe { &*(l as *const NMHDR) };
            if notice.code == NM_CUSTOMDRAW
                && matches!(
                    notice.idFrom as i32,
                    TOGGLE | DISCOVER | NEW_PIN | SWAP | ADD | REMOVE | SAVE | LISTEN_ADDRESSES
                )
            {
                return theme::button(unsafe { &*(l as *const NMCUSTOMDRAW) });
            }
        }
        _ => {}
    }
    let handled = CURRENT.with(|current| {
        let mut app = current.try_borrow_mut().ok()?;
        let app = app.as_mut()?;
        match message {
            WM_SIZE => app.ui.layout(),
            WM_DPICHANGED => {
                let bounds = unsafe { &*(l as *const RECT) };
                unsafe {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        bounds.left,
                        bounds.top,
                        bounds.right - bounds.left,
                        bounds.bottom - bounds.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                app.ui.refresh_fonts();
                app.ui.layout();
            }
            WM_TIMER if w == TIMER => app.poll(),
            WM_DISPLAYCHANGE => app.refresh_monitors(),
            WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize && app.address_list_open() => {
                app.close_address_list(false);
            }
            WM_LBUTTONDOWN if app.address_list_open() => app.close_address_list(false),
            ADDRESS_FOCUS_CHANGED => {
                let focus = unsafe { GetFocus() };
                if focus != app.ui.handle(ADDRESS_LIST) && focus != app.ui.handle(LISTEN_ADDRESSES)
                {
                    app.close_address_list(false);
                }
            }
            WM_COMMAND => app.command((w & 0xffff) as i32, ((w >> 16) & 0xffff) as u32),
            WM_CLOSE => {
                app.close_address_list(false);
                if app.icon.can_hide() {
                    unsafe { ShowWindow(hwnd, SW_HIDE) };
                } else {
                    app.exit();
                }
            }
            CALLBACK => app.tray_action((l as u32) & 0xffff),
            SHOW_WINDOW => app.show(),
            _ if message == app.icon.taskbar_created && message != 0 => app.icon.add(),
            _ => return None,
        }
        Some(0)
    });
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, w, l) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{desktop::ListenAddresses, network::AddressKey};
    use estab_protocol::{Packet, Sample, Surface};
    use std::{
        io::Write,
        net::{TcpListener, TcpStream},
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn native_controls_save_rules_and_start_and_stop_the_receiver() {
        theme::init();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("profiles.toml");
        let mut config = Config::load(None).unwrap();
        config.eraser_button = Button::Secondary;
        config
            .shortcuts
            .insert("mspaint.exe".into(), "Ctrl+Z".into());
        storage::write_toml(&path, &config).unwrap();

        let available = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = available.local_addr().unwrap();
        drop(available);
        let instance = unsafe { GetModuleHandleW(null_mut()) };
        let class_name = wide("EsTabSettingsSmokeTest");
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            ..WNDCLASSW::default()
        };
        assert_ne!(unsafe { RegisterClassW(&class) }, 0);
        let window = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide("EsTab 测试").as_ptr(),
                STYLE,
                0,
                0,
                783,
                704,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            )
        };
        assert!(!window.is_null());
        let _window = TestWindow(window);
        theme::window(window);

        let worker = DesktopWorker::new(
            path.clone(),
            Profiles::from_config(&config).unwrap(),
            folder.path().join("desktop.toml"),
            None,
            true,
        )
        .unwrap();
        let mut app = App::new(
            window,
            Widgets::new(window, instance).unwrap(),
            Icon::new(window, instance),
            worker,
            config,
            Settings {
                port: address.port(),
                ..Settings::default()
            },
            true,
        );
        app.init(&path);
        assert_aligned_layout(&app.ui);
        let mut minimum = MINMAXINFO::default();
        Widgets::min_track(window, &mut minimum);
        unsafe {
            SetWindowPos(
                window,
                null_mut(),
                0,
                0,
                minimum.ptMinTrackSize.x,
                minimum.ptMinTrackSize.y,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        app.ui.layout();
        assert_aligned_layout(&app.ui);
        assert_eq!(app.ui.combo_index(ERASER), 1);
        app.ui.set(APP, "photoshop.exe");
        app.ui.set(KEY, "Ctrl+Alt+Z");
        app.icon.add();
        let registered = app.icon.can_hide();
        println!("Explorer accepted the EsTab notification icon: {registered}");
        CURRENT.with(|current| current.replace(Some(app)));
        click(window, ADD);
        click(window, SWAP);
        wait_for(window, FEEDBACK, "已保存");
        let updated = Config::load(Some(&path)).unwrap();
        assert_eq!(updated.eraser_button, Button::Primary);
        assert_eq!(updated.shortcuts["photoshop.exe"], "Ctrl+Alt+Z");
        assert_eq!(updated.shortcuts["mspaint.exe"], "Ctrl+Z");
        let rules = unsafe { GetDlgItem(window, RULES) };
        let home = windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_HOME;
        unsafe { SendMessageW(rules, WM_KEYDOWN, home as WPARAM, 0) };
        CURRENT.with(|current| {
            let current = current.borrow();
            let ui = &current.as_ref().unwrap().ui;
            assert_eq!(ui.text(APP), "mspaint.exe");
            assert_eq!(ui.text(KEY), "Ctrl+Z");
        });
        assert_dark_rule_selection(rules);

        let first = AddressKey {
            interface: "Ethernet".into(),
            ip: "192.0.2.2".parse().unwrap(),
        };
        let second = AddressKey {
            interface: "WLAN".into(),
            ip: "198.51.100.2".parse().unwrap(),
        };
        let addresses = vec![
            LocalAddress {
                name: "以太网".into(),
                key: first.clone(),
            },
            LocalAddress {
                name: "Wi-Fi".into(),
                key: second.clone(),
            },
        ];
        CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            let app = current.as_mut().unwrap();
            app.ui.combo_pick(MODE, 1);
            app.change_mode();
            app.addresses_discovered(Ok(addresses));
        });
        click(window, LISTEN_ADDRESSES);
        let list = unsafe { GetDlgItem(window, ADDRESS_LIST) };
        CURRENT.with(|current| current.borrow().as_ref().unwrap().ui.layout());
        assert_eq!(unsafe { GetTopWindow(window) }, list);
        let pin = unsafe { GetDlgItem(window, PIN) };
        let style = unsafe { GetWindowLongW(pin, GWL_STYLE) } as u32;
        assert_eq!(
            style & (WS_CLIPSIBLINGS | ES_READONLY as u32),
            WS_CLIPSIBLINGS | ES_READONLY as u32
        );
        for row in [2, 3] {
            toggle_checkbox(list, row);
        }
        assert_listen_choice(ListenAddresses::Selected {
            addresses: vec![first.clone(), second.clone()],
        });
        toggle_checkbox(list, 0);
        assert_listen_choice(ListenAddresses::AllIpv4);
        assert_eq!(unsafe { SendMessageW(list, LB_GETSELCOUNT, 0, 0) }, 1);
        toggle_checkbox(list, 2);
        assert_listen_choice(ListenAddresses::Selected {
            addresses: vec![first.clone()],
        });
        toggle_checkbox(list, 1);
        assert_listen_choice(ListenAddresses::Selected {
            addresses: vec![first, second],
        });
        click(window, LISTEN_ADDRESSES);
        CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            let app = current.as_mut().unwrap();
            assert!(!app.address_list_open());
            assert!(app.ui.text(PIN).is_empty());
            app.phase = Phase::Waiting;
            app.handle_event(Event::Pin("001234".into()));
            app.refresh();
            assert_eq!(app.ui.text(PIN), "001234");
            assert_edit_text_aligned(&app.ui, PIN_LABEL, PIN);
            assert_edit_text_aligned(&app.ui, PORT_LABEL, PORT);
            assert_double_click_copies_pin(pin);
            app.handle_event(Event::PinUsed);
            app.refresh();
            assert!(app.ui.text(PIN).is_empty());
            app.phase = Phase::Stopped;
            app.ui.combo_pick(MODE, 2);
            app.change_mode();
            app.ui.set(PEER, "192.0.2.2");
            assert_edit_text_aligned(&app.ui, PEER_LABEL, PEER);
            assert_edit_text_aligned(&app.ui, PORT_LABEL, PORT);
            app.ui.combo_pick(MODE, 0);
            app.change_mode();
        });

        click(window, TOGGLE);
        wait_for(window, STATE, "等待平板连接");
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
        tablet
            .write_all(
                &Packet::Sample(Sample {
                    in_range: true,
                    contact: true,
                    pressure: 13000,
                    ..Sample::default()
                })
                .encode(),
            )
            .unwrap();
        wait_for(window, STATE, "平板已连接");
        if registered {
            unsafe { SendMessageW(window, WM_CLOSE, 0, 0) };
            // Closing the settings window with an icon must not send a stop/exit request.
            wait_for(window, STATE, "平板已连接");
        }
        click(window, TOGGLE);
        wait_for(window, STATE, "已停止");
        assert!(TcpStream::connect(address).is_err());
    }

    struct TestWindow(HWND);

    impl Drop for TestWindow {
        fn drop(&mut self) {
            CURRENT.with(|current| current.replace(None));
            if unsafe { IsWindow(self.0) } != 0 {
                unsafe { DestroyWindow(self.0) };
            }
        }
    }

    fn click(window: HWND, control: i32) {
        unsafe { SendMessageW(window, WM_COMMAND, control as usize, 0) };
    }

    fn assert_dark_rule_selection(list: HWND) {
        use windows_sys::Win32::{
            Foundation::POINT,
            Graphics::Gdi::{
                CLR_INVALID, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
                GetDC, GetPixel, MapWindowPoints, ReleaseDC, SelectObject,
            },
        };

        unsafe {
            let selected = SendMessageW(list, LB_GETCURSEL, 0, 0);
            assert!(selected >= 0);
            let mut client = RECT::default();
            assert_ne!(GetClientRect(list, &mut client), 0);
            let source = GetDC(list);
            assert!(!source.is_null());
            let dc = CreateCompatibleDC(source);
            let bitmap = CreateCompatibleBitmap(source, client.right, client.bottom);
            ReleaseDC(list, source);
            assert!(!dc.is_null() && !bitmap.is_null());
            let previous = SelectObject(dc, bitmap);
            SendMessageW(
                list,
                WM_PRINTCLIENT,
                dc as WPARAM,
                (PRF_CLIENT | PRF_ERASEBKGND) as LPARAM,
            );
            let row_bounds = |index| {
                let mut row = RECT::default();
                assert_ne!(
                    SendMessageW(list, LB_GETITEMRECT, index, (&raw mut row) as LPARAM),
                    LB_ERR as isize
                );
                row
            };
            let background = |row: RECT| GetPixel(dc, row.right - 8, (row.top + row.bottom) / 2);
            let row = row_bounds(selected as usize);
            let selection = background(row);
            let other = background(row_bounds(usize::from(selected == 0)));
            let mut key = POINT::default();
            MapWindowPoints(GetDlgItem(GetParent(list), KEY_COLUMN), list, &mut key, 1);
            let bright_text = |left, right| {
                (left..right).any(|x| {
                    (row.top + 1..row.bottom - 1).any(|y| {
                        let color = GetPixel(dc, x, y);
                        color != CLR_INVALID && color & 0x00c0_c0c0 == 0x00c0_c0c0
                    })
                })
            };
            let both_columns_visible =
                bright_text(row.left + 1, key.x) && bright_text(key.x, row.right - 1);
            SelectObject(dc, previous);
            DeleteObject(bitmap);
            DeleteDC(dc);
            assert_ne!(selection, other, "the selected row must be distinguishable");
            assert_eq!(
                selection & 0x0080_8080,
                0,
                "the selection background must be dark"
            );
            assert!(
                both_columns_visible,
                "both selected columns must show light text"
            );
        }
    }

    fn assert_aligned_layout(ui: &Widgets) {
        let bounds = |id| {
            let mut bounds = RECT::default();
            assert_ne!(unsafe { GetWindowRect(ui.handle(id), &mut bounds) }, 0);
            bounds
        };
        let action = bounds(TOGGLE);
        for id in [DISCOVER, NEW_PIN, SWAP, ADD, REMOVE, SAVE] {
            let actual = bounds(id);
            assert_eq!(
                actual.right - actual.left,
                action.right - action.left,
                "button {id}"
            );
            assert_eq!(
                actual.bottom - actual.top,
                action.bottom - action.top,
                "button {id}"
            );
            if id != ADD {
                assert_eq!(
                    (actual.left, actual.right),
                    (action.left, action.right),
                    "button {id}"
                );
            }
        }
        for ids in [
            &[MODE_LABEL, MODE, PORT_LABEL, PORT, TOGGLE][..],
            &[PEER_LABEL, PEER, DEVICES, LISTEN_ADDRESSES, DISCOVER][..],
            &[PIN_LABEL, PIN, NEW_PIN][..],
            &[TARGET_LABEL, TARGET][..],
            &[ERASER_LABEL, ERASER, DEFAULT_LABEL, DEFAULT, SWAP][..],
            &[APP, KEY, ADD, REMOVE][..],
        ] {
            let first = bounds(ids[0]);
            for &id in &ids[1..] {
                let actual = bounds(id);
                assert_eq!(
                    (actual.top, actual.bottom),
                    (first.top, first.bottom),
                    "row member {id}"
                );
            }
        }
        let address = bounds(LISTEN_ADDRESSES);
        for id in [PEER, PIN, TARGET] {
            let actual = bounds(id);
            assert_eq!((actual.left, actual.right), (address.left, address.right));
        }
        let first_label = bounds(PEER_LABEL);
        assert_eq!(bounds(PIN_LABEL).left, first_label.left);
        assert_eq!(bounds(APP_COLUMN).left, bounds(APP).left);
        assert_eq!(bounds(KEY_COLUMN).left, bounds(KEY).left);
        assert!(bounds(TARGET).bottom < bounds(PROFILES).top);
        assert!(bounds(RULES).bottom < bounds(APP_LABEL).top);
        assert!(bounds(FILE).top > bounds(APP).bottom);
    }

    fn assert_edit_text_aligned(ui: &Widgets, label: i32, edit: i32) {
        use windows_sys::Win32::{
            Foundation::POINT,
            Graphics::Gdi::{
                ClientToScreen, GetDC, GetTextMetricsW, ReleaseDC, SelectObject, TEXTMETRICW,
            },
            UI::Controls::EM_POSFROMCHAR,
        };

        let mut bounds = RECT::default();
        let mut label_origin = POINT::default();
        let mut edit_origin = POINT::default();
        let mut metrics = TEXTMETRICW::default();
        unsafe {
            let hwnd = ui.handle(label);
            assert_ne!(GetClientRect(hwnd, &mut bounds), 0);
            assert_ne!(ClientToScreen(hwnd, &mut label_origin), 0);
            assert_ne!(ClientToScreen(ui.handle(edit), &mut edit_origin), 0);
            let dc = GetDC(hwnd);
            assert!(!dc.is_null());
            let previous = SelectObject(dc, ui.message(label, WM_GETFONT, 0, 0) as _);
            let measured = GetTextMetricsW(dc, &mut metrics);
            SelectObject(dc, previous);
            ReleaseDC(hwnd, dc);
            assert_ne!(measured, 0);
        }
        let first_character = ui.message(edit, EM_POSFROMCHAR, 0, 0);
        assert_ne!(first_character, -1);
        let edit_top = edit_origin.y + ((first_character >> 16) as i16) as i32;
        let label_top = label_origin.y + (bounds.bottom - metrics.tmHeight) / 2;
        assert_eq!(
            edit_top, label_top,
            "edit {edit} text must align with label {label}"
        );
    }

    fn assert_double_click_copies_pin(field: HWND) {
        use std::cell::Cell;
        use windows_sys::Win32::UI::{
            Controls::EM_GETSEL,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        };

        // Observe the native copy request without changing the user's clipboard.
        unsafe extern "system" fn intercept(
            hwnd: HWND,
            message: u32,
            w: WPARAM,
            l: LPARAM,
            _id: usize,
            data: usize,
        ) -> LRESULT {
            if message == WM_COPY {
                let selection = unsafe { SendMessageW(hwnd, EM_GETSEL, 0, 0) };
                unsafe { &*(data as *const Cell<isize>) }.set(selection);
                return 0;
            }
            unsafe { DefSubclassProc(hwnd, message, w, l) }
        }
        let copied = Cell::new(-1isize);
        unsafe {
            assert_ne!(
                SetWindowSubclass(field, Some(intercept), 1, &copied as *const _ as usize),
                0
            );
            SendMessageW(field, WM_LBUTTONDBLCLK, 0, 0);
            RemoveWindowSubclass(field, Some(intercept), 1);
        }
        assert_eq!(copied.get(), 6 << 16);
    }

    fn toggle_checkbox(list: HWND, row: usize) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
        unsafe {
            SendMessageW(list, LB_SETCARETINDEX, row, 0);
            SendMessageW(list, WM_KEYDOWN, VK_SPACE as WPARAM, 0);
        }
    }

    fn assert_listen_choice(expected: ListenAddresses) {
        CURRENT.with(|current| {
            let current = current.borrow();
            assert_eq!(
                current.as_ref().unwrap().settings.listen_addresses.as_ref(),
                Some(&expected)
            );
        });
    }

    fn wait_for(window: HWND, control: i32, text: &str) {
        let limit = Instant::now() + Duration::from_secs(4);
        loop {
            unsafe { SendMessageW(window, WM_TIMER, TIMER, 0) };
            let value = CURRENT.with(|current| current.borrow().as_ref().unwrap().ui.text(control));
            if value.starts_with(text) {
                return;
            }
            assert!(Instant::now() < limit, "expected {text}, saw {value}");
            thread::sleep(Duration::from_millis(15));
        }
    }
}
