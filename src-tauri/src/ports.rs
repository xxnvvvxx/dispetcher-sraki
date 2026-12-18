//! Сетевые соединения и порты с привязкой к процессам.

use netstat2::{get_sockets_info, AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo};
use serde::Serialize;

#[derive(Serialize)]
pub struct Conn {
    pub proto: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub pid: u32,
}

pub fn list() -> Result<Vec<Conn>, String> {
    let af = AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6;
    let pf = ProtocolFlags::TCP | ProtocolFlags::UDP;
    let sockets = get_sockets_info(af, pf).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(sockets.len());
    for s in sockets {
        let pid = s.associated_pids.first().copied().unwrap_or(0);
        match s.protocol_socket_info {
            ProtocolSocketInfo::Tcp(t) => out.push(Conn {
                proto: if t.local_addr.is_ipv6() { "TCP6" } else { "TCP" }.into(),
                local_addr: t.local_addr.to_string(),
                local_port: t.local_port,
                remote_addr: t.remote_addr.to_string(),
                remote_port: t.remote_port,
                state: t.state.to_string(),
                pid,
            }),
            ProtocolSocketInfo::Udp(u) => out.push(Conn {
                proto: if u.local_addr.is_ipv6() { "UDP6" } else { "UDP" }.into(),
                local_addr: u.local_addr.to_string(),
                local_port: u.local_port,
                remote_addr: String::new(),
                remote_port: 0,
                state: String::new(),
                pid,
            }),
        }
    }
    Ok(out)
}

/// Разорвать TCP-соединение (только IPv4, нужны права администратора).
#[cfg(windows)]
pub fn close_tcp(local: &str, lport: u16, remote: &str, rport: u16) -> Result<(), String> {
    use std::net::Ipv4Addr;
    use windows::Win32::NetworkManagement::IpHelper::{
        SetTcpEntry, MIB_TCPROW_LH, MIB_TCPROW_LH_0, MIB_TCP_STATE_DELETE_TCB,
    };
    let la: Ipv4Addr = local.parse().map_err(|_| "Закрыть можно только IPv4-соединение")?;
    let ra: Ipv4Addr = remote.parse().map_err(|_| "Закрыть можно только IPv4-соединение")?;
    // Адреса в сетевом порядке байт, порты — тоже, в младших 16 битах.
    let row = MIB_TCPROW_LH {
        Anonymous: MIB_TCPROW_LH_0 { State: MIB_TCP_STATE_DELETE_TCB },
        dwLocalAddr: u32::from_ne_bytes(la.octets()),
        dwLocalPort: (lport.to_be()) as u32,
        dwRemoteAddr: u32::from_ne_bytes(ra.octets()),
        dwRemotePort: (rport.to_be()) as u32,
    };
    let rc = unsafe { SetTcpEntry(&row) };
    match rc {
        0 => Ok(()),
        5 | 317 => Err("Нет прав: перезапусти программу от администратора".into()),
        n => Err(format!("Windows вернула ошибку {n}")),
    }
}

#[cfg(not(windows))]
pub fn close_tcp(_: &str, _: u16, _: &str, _: u16) -> Result<(), String> {
    Err("Только для Windows".into())
}
