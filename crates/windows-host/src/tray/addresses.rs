use super::{
    App, Phase,
    widgets::{ADDRESS_LIST, DETAIL, DISCOVER, LISTEN_ADDRESSES, wide},
};
use crate::{
    desktop::{Command, ListenAddresses, Mode},
    network::LocalAddress,
};
use std::{io, net::SocketAddr, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND, RECT},
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};

const ALL_IPV4: &str = "所有 IPv4（0.0.0.0）";

impl App {
    pub(super) fn discover_addresses(&mut self) {
        if !self.discovering_addresses {
            self.discovering_addresses = true;
            self.worker.send(Command::DiscoverAddresses);
            self.refresh();
        }
    }

    pub(super) fn addresses_discovered(&mut self, result: io::Result<Vec<LocalAddress>>) {
        self.discovering_addresses = false;
        let editing = self.settings.mode == Mode::Listen && self.phase == Phase::Stopped;
        match result {
            Ok(addresses) => {
                self.settings.refresh_listen_addresses(&addresses);
                self.addresses = addresses;
                if editing {
                    self.rebuild_address_list();
                    let detail = if self.addresses.is_empty() {
                        "没有可用的物理网卡地址。请检查网线或 Wi-Fi，或选择「所有 IPv4」。"
                    } else if self.has_unavailable_selection() {
                        "先前的监听地址已不可用，请重新选择。"
                    } else {
                        "选择本机监听地址，然后启动接收器。"
                    };
                    self.ui.set(DETAIL, detail);
                }
            }
            Err(error) => {
                if editing {
                    self.ui.set(DETAIL, &error.to_string());
                }
            }
        }
    }

    fn has_unavailable_selection(&self) -> bool {
        match &self.settings.listen_addresses {
            Some(ListenAddresses::Selected { addresses }) => addresses
                .iter()
                .any(|key| !self.addresses.iter().any(|address| &address.key == key)),
            None => !self.settings.pc_ip.is_empty(),
            Some(ListenAddresses::AllIpv4) => false,
        }
    }

    pub(super) fn address_caption(&self) -> String {
        if self.has_unavailable_selection() && self.phase == Phase::Stopped {
            return "监听地址需重新选择".into();
        }
        match &self.settings.listen_addresses {
            Some(ListenAddresses::AllIpv4) => ALL_IPV4.into(),
            Some(ListenAddresses::Selected { addresses }) => match addresses.as_slice() {
                [] => "选择监听地址".into(),
                [only] => self
                    .addresses
                    .iter()
                    .find(|address| &address.key == only)
                    .map_or_else(|| only.ip.to_string(), LocalAddress::label),
                many => format!("已选 {} 个地址", many.len()),
            },
            None => "选择监听地址".into(),
        }
    }

    fn first_physical_row(&self) -> usize {
        if self.addresses.len() > 1 { 2 } else { 1 }
    }

    fn rebuild_address_list(&self) {
        let caret = self.ui.message(ADDRESS_LIST, LB_GETCARETINDEX, 0, 0);
        self.ui.message(ADDRESS_LIST, LB_RESETCONTENT, 0, 0);
        let labels = std::iter::once(ALL_IPV4.to_owned())
            .chain((self.addresses.len() > 1).then(|| "全选可用物理地址".into()))
            .chain(self.addresses.iter().map(LocalAddress::label));
        for label in labels {
            self.ui.message(
                ADDRESS_LIST,
                LB_ADDSTRING,
                0,
                wide(&label).as_ptr() as isize,
            );
        }
        self.sync_address_checks();
        let count = self.ui.message(ADDRESS_LIST, LB_GETCOUNT, 0, 0);
        if caret >= 0 && caret < count {
            self.ui
                .message(ADDRESS_LIST, LB_SETCARETINDEX, caret as usize, 0);
        }
        self.ui.layout();
    }

    fn sync_address_checks(&self) {
        let first = self.first_physical_row();
        let choices = self.settings.listen_addresses.as_ref();
        self.set_address_check(0, choices == Some(&ListenAddresses::AllIpv4));
        let mut all_checked = true;
        for (index, address) in self.addresses.iter().enumerate() {
            let checked = matches!(
                choices,
                Some(ListenAddresses::Selected { addresses }) if addresses.contains(&address.key)
            );
            all_checked &= checked;
            self.set_address_check(first + index, checked);
        }
        if first == 2 {
            self.set_address_check(1, all_checked);
        }
    }

    fn set_address_check(&self, index: usize, checked: bool) {
        self.ui.message(
            ADDRESS_LIST,
            LB_SETSEL,
            usize::from(checked),
            index as isize,
        );
    }

    pub(super) fn address_list_open(&self) -> bool {
        self.ui.is_shown(ADDRESS_LIST)
    }

    pub(super) fn toggle_address_list(&mut self) {
        if self.address_list_open() {
            self.close_address_list(true);
        } else if self.phase == Phase::Stopped
            && self.settings.mode == Mode::Listen
            && !self.exiting
        {
            self.rebuild_address_list();
            self.discover_addresses();
            let list = self.ui.handle(ADDRESS_LIST);
            unsafe {
                SetWindowPos(
                    list,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                SetFocus(list);
            }
        }
    }

    pub(super) fn close_address_list(&self, restore_focus: bool) {
        if self.address_list_open() {
            self.ui.visible(ADDRESS_LIST, false);
            if restore_focus {
                unsafe { SetFocus(self.ui.handle(LISTEN_ADDRESSES)) };
            }
        }
    }

    pub(super) fn address_check_changed(&mut self) {
        if self.phase != Phase::Stopped
            || self.settings.mode != Mode::Listen
            || !self.address_list_open()
        {
            return;
        }
        let row = self.ui.message(ADDRESS_LIST, LB_GETCARETINDEX, 0, 0);
        let Ok(row) = usize::try_from(row) else {
            return;
        };
        let first = self.first_physical_row();
        let checked = |index| self.ui.message(ADDRESS_LIST, LB_GETSEL, index, 0) > 0;
        let choices = if checked(0) && (row == 0 || !checked(row)) {
            ListenAddresses::AllIpv4
        } else {
            let select_all = (row == 1 && first == 2).then(|| checked(1));
            let addresses = self
                .addresses
                .iter()
                .enumerate()
                .filter(|(index, _)| select_all.unwrap_or_else(|| checked(first + index)))
                .map(|(_, address)| address.key.clone())
                .collect();
            ListenAddresses::Selected { addresses }
        };
        if self.settings.listen_addresses.as_ref() != Some(&choices) {
            let detail = if choices == ListenAddresses::AllIpv4 {
                "启动后监听所有 IPv4，包括 VPN 和虚拟网卡。"
            } else {
                "启动接收器以应用所选监听地址。"
            };
            self.settings.select_listen_addresses(choices.clone());
            self.worker.send(Command::SaveListenAddresses(choices));
            self.ui.set(DETAIL, detail);
        }
        self.sync_address_checks();
        self.refresh();
    }

    pub(super) fn show_wifi_listeners(&self) {
        let targets = self
            .addresses_for_tablet()
            .iter()
            .map(SocketAddr::to_string)
            .collect::<Vec<_>>()
            .join("、");
        let detail = match self.listen_endpoints.as_slice() {
            [address] if address.ip().is_unspecified() => {
                if targets.is_empty() {
                    format!(
                        "监听所有 IPv4 · 端口 {} · 请在平板填写电脑的实际 IP",
                        address.port()
                    )
                } else {
                    format!("监听所有 IPv4 · 平板可填 {targets}")
                }
            }
            _ => format!("请在平板选择「Wi-Fi 连接电脑」并填写 {targets}"),
        };
        self.ui.set(DETAIL, &detail);
    }

    fn addresses_for_tablet(&self) -> Vec<SocketAddr> {
        if let [wildcard] = self.listen_endpoints.as_slice()
            && wildcard.ip().is_unspecified()
        {
            let mut targets = self
                .addresses
                .iter()
                .map(|entry| SocketAddr::from((entry.key.ip, wildcard.port())))
                .collect::<Vec<_>>();
            targets.sort_unstable();
            targets.dedup();
            targets
        } else {
            self.listen_endpoints.clone()
        }
    }

    pub(super) fn copy_wifi_address(&self) {
        let targets = self.addresses_for_tablet();
        let address = match targets.as_slice() {
            [] => {
                self.ui.set(DETAIL, "请在平板填写电脑实际可达的 IP。");
                return;
            }
            [only] => *only,
            _ => unsafe {
                let menu = CreatePopupMenu();
                if menu.is_null() {
                    return;
                }
                for (index, address) in targets.iter().enumerate() {
                    AppendMenuW(
                        menu,
                        MF_STRING,
                        index + 1,
                        wide(&address.to_string()).as_ptr(),
                    );
                }
                let mut rect = RECT::default();
                GetWindowRect(self.ui.handle(DISCOVER), &mut rect);
                let chosen = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTALIGN | TPM_RIGHTBUTTON,
                    rect.right,
                    rect.bottom,
                    0,
                    self.window,
                    null_mut(),
                );
                DestroyMenu(menu);
                if chosen <= 0 {
                    return;
                }
                targets[chosen as usize - 1]
            },
        };
        let detail = match write_clipboard(self.window, &address.ip().to_string()) {
            Ok(()) => format!("已复制 IP {} · 平板端口 {}", address.ip(), address.port()),
            Err(error) => format!("复制 IP 失败 · {error}"),
        };
        self.ui.set(DETAIL, &detail);
    }
}

fn write_clipboard(window: HWND, value: &str) -> io::Result<()> {
    let text = wide(value);
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text.as_slice()));
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let buffer = GlobalLock(memory).cast::<u16>();
            if buffer.is_null() {
                return Err(io::Error::last_os_error());
            }
            text.as_ptr().copy_to_nonoverlapping(buffer, text.len());
            GlobalUnlock(memory);
            if OpenClipboard(window) == 0 {
                return Err(io::Error::last_os_error());
            }
            let success =
                EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT as u32, memory).is_null();
            let result = if success {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            };
            CloseClipboard();
            result
        })();
        if result.is_err() {
            GlobalFree(memory);
        }
        result
    }
}
