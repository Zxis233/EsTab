use serde::{Deserialize, Serialize};
use std::{
    io,
    net::Ipv4Addr,
    ptr::{addr_of, null_mut},
    slice,
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND, NO_ERROR},
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfEntry2Ex, GetUnicastIpAddressTable, MIB_IF_ROW2,
            MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE,
            MibIfEntryNormalWithoutStatistics,
        },
        Ndis::{IfOperStatusUp, TUNNEL_TYPE_NONE},
    },
    Networking::WinSock::{AF_INET, IpDadStatePreferred},
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct AddressKey {
    pub interface: String,
    pub ip: Ipv4Addr,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LocalAddress {
    pub key: AddressKey,
    pub name: String,
}

impl LocalAddress {
    pub(crate) fn label(&self) -> String {
        format!("{} · {}", self.name, self.key.ip)
    }
}

struct UnicastTable(*mut MIB_UNICASTIPADDRESS_TABLE);

impl Drop for UnicastTable {
    fn drop(&mut self) {
        unsafe { FreeMibTable(self.0.cast()) };
    }
}

pub(crate) fn physical_ipv4_addresses() -> io::Result<Vec<LocalAddress>> {
    let mut table = null_mut();
    match unsafe { GetUnicastIpAddressTable(AF_INET, &mut table) } {
        NO_ERROR => {}
        ERROR_NOT_FOUND => return Ok(Vec::new()),
        status => return Err(ip_helper_error("读取本机 IPv4 地址", status)),
    }
    if table.is_null() {
        return Ok(Vec::new());
    }
    let table = UnicastTable(table);
    // The API allocates NumEntries rows beginning at the aligned Table field.
    let count = unsafe { (*table.0).NumEntries as usize };
    if count == 0 {
        return Ok(Vec::new());
    }
    let rows = unsafe {
        slice::from_raw_parts(
            addr_of!((*table.0).Table).cast::<MIB_UNICASTIPADDRESS_ROW>(),
            count,
        )
    };

    let mut addresses: Vec<LocalAddress> = Vec::new();
    for row in rows {
        if row.DadState != IpDadStatePreferred || unsafe { row.Address.si_family } != AF_INET {
            continue;
        }
        let ip = Ipv4Addr::from(unsafe { row.Address.Ipv4.sin_addr.S_un.S_addr }.to_ne_bytes());
        if ip.is_unspecified()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_multicast()
            || ip.is_broadcast()
        {
            continue;
        }

        let mut interface = MIB_IF_ROW2 {
            InterfaceLuid: row.InterfaceLuid,
            ..MIB_IF_ROW2::default()
        };
        match unsafe { GetIfEntry2Ex(MibIfEntryNormalWithoutStatistics, &mut interface) } {
            NO_ERROR => {}
            ERROR_FILE_NOT_FOUND | ERROR_NOT_FOUND => continue, // The interface disappeared.
            status => return Err(ip_helper_error("读取网卡属性", status)),
        }
        const HARDWARE_INTERFACE: u8 = 1;
        if interface.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE == 0
            || interface.OperStatus != IfOperStatusUp
            || interface.TunnelType != TUNNEL_TYPE_NONE
        {
            continue;
        }

        let guid = interface.InterfaceGuid;
        let suffix = u64::from_be_bytes(guid.data4);
        let interface_id = format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            guid.data1,
            guid.data2,
            guid.data3,
            suffix >> 48,
            suffix & 0x0000_ffff_ffff_ffff,
        );
        let end = interface
            .Alias
            .iter()
            .position(|&character| character == 0)
            .unwrap_or(interface.Alias.len());
        addresses.push(LocalAddress {
            key: AddressKey {
                interface: interface_id,
                ip,
            },
            name: String::from_utf16_lossy(&interface.Alias[..end]),
        });
    }
    addresses.sort_by(|a, b| {
        (&a.name, a.key.ip, &a.key.interface).cmp(&(&b.name, b.key.ip, &b.key.interface))
    });
    addresses.dedup_by(|a, b| a.key == b.key);
    Ok(addresses)
}

fn ip_helper_error(action: &str, status: u32) -> io::Error {
    let error = io::Error::from_raw_os_error(status as i32);
    io::Error::new(error.kind(), format!("{action}失败 · {error}"))
}
