//! Win32 plumbing: who owns a port, what is that process, and how to end it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
    MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};

#[derive(Clone, Debug)]
pub struct Owner {
    pub pid: u32,
    pub name: String,
}

impl Owner {
    /// The process name without its ".exe".
    pub fn display_name(&self) -> &str {
        strip_exe(&self.name)
    }

    /// PIDs Windows will never let you (or should never let you) terminate.
    pub fn is_protected(&self) -> bool {
        self.pid == 0 || self.pid == 4 || self.pid == unsafe { GetCurrentProcessId() }
    }
}

/// A port in use and every process holding it.
#[derive(Clone, Debug)]
pub struct Listener {
    pub port: u16,
    pub owners: Vec<Owner>,
}

/// All processes with a TCP listener or a UDP socket bound to `port`.
pub fn find_owners(port: u16) -> Result<Vec<Owner>, String> {
    let pids: BTreeSet<u32> = sockets()?.into_iter().filter(|&(p, _)| p == port).map(|(_, pid)| pid).collect();
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    let names = process_names();
    Ok(pids.into_iter().map(|pid| owner(pid, &names)).collect())
}

/// Every port with a TCP listener on it, sorted by port, one entry per port.
pub fn listening() -> Result<Vec<Listener>, String> {
    let pairs = listener_sockets()?;
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let names = process_names();
    Ok(group(pairs)
        .into_iter()
        .map(|(port, pids)| Listener { port, owners: pids.into_iter().map(|pid| owner(pid, &names)).collect() })
        .collect())
}

/// Dedupe `(port, pid)` pairs into port → PIDs, both sorted.
fn group(pairs: impl IntoIterator<Item = (u16, u32)>) -> BTreeMap<u16, BTreeSet<u32>> {
    let mut ports: BTreeMap<u16, BTreeSet<u32>> = BTreeMap::new();
    for (port, pid) in pairs {
        ports.entry(port).or_default().insert(pid);
    }
    ports
}

fn owner(pid: u32, names: &HashMap<u32, String>) -> Owner {
    let name = names.get(&pid).cloned().unwrap_or_else(|| match pid {
        0 => "System Idle Process".into(),
        4 => "System".into(),
        _ => "<unknown>".into(),
    });
    Owner { pid, name }
}

fn strip_exe(name: &str) -> &str {
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name)
}

/// `(port, pid)` for every TCP listener, IPv4 and IPv6.
fn listener_sockets() -> Result<Vec<(u16, u32)>, String> {
    let mut pairs = Vec::new();
    for row in tcp_table::<MIB_TCPROW_OWNER_PID>(AF_INET.0 as u32)? {
        pairs.push((port_of(row.dwLocalPort), row.dwOwningPid));
    }
    for row in tcp_table::<MIB_TCP6ROW_OWNER_PID>(AF_INET6.0 as u32)? {
        pairs.push((port_of(row.dwLocalPort), row.dwOwningPid));
    }
    Ok(pairs)
}

/// `(port, pid)` for every TCP listener and every bound UDP socket.
fn sockets() -> Result<Vec<(u16, u32)>, String> {
    let mut pairs = listener_sockets()?;
    for row in udp_table::<MIB_UDPROW_OWNER_PID>(AF_INET.0 as u32)? {
        pairs.push((port_of(row.dwLocalPort), row.dwOwningPid));
    }
    for row in udp_table::<MIB_UDP6ROW_OWNER_PID>(AF_INET6.0 as u32)? {
        pairs.push((port_of(row.dwLocalPort), row.dwOwningPid));
    }
    Ok(pairs)
}

/// Terminate a process and wait briefly for it to actually go away.
pub fn kill(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == 4 {
        return Err("That's a core Windows process. Not touching it.".into());
    }
    if pid == unsafe { GetCurrentProcessId() } {
        return Err("Refusing to kill myself.".into());
    }
    unsafe {
        let handle =
            OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|e| friendly(&e))?;
        let result = TerminateProcess(handle, 1).map_err(|e| friendly(&e));
        if result.is_ok() {
            WaitForSingleObject(handle, 2000);
        }
        let _ = CloseHandle(handle);
        result
    }
}

fn friendly(e: &windows::core::Error) -> String {
    match e.code().0 as u32 & 0xFFFF {
        5 => "Access denied. Run portkilla as administrator.".into(),
        87 => "That process is already gone.".into(),
        _ => e.message().to_string(),
    }
}

fn port_of(raw: u32) -> u16 {
    u16::from_be(raw as u16)
}

/// Reads a `MIB_*TABLE_OWNER_PID` blob: a `u32` count followed by rows.
fn read_rows<Row: Copy>(buf: &[u32]) -> Vec<Row> {
    let count = buf[0] as usize;
    let first = unsafe { (buf.as_ptr() as *const u8).add(rows_offset::<Row>()) as *const Row };
    (0..count).map(|i| unsafe { std::ptr::read_unaligned(first.add(i)) }).collect()
}

fn rows_offset<Row>() -> usize {
    // dwNumEntries is a u32; the row array follows at the row's alignment.
    let align = align_of::<Row>();
    size_of::<u32>().div_ceil(align) * align
}

fn fetch_table(mut call: impl FnMut(*mut c_void, &mut u32) -> u32) -> Result<Vec<u32>, String> {
    let mut size = 0u32;
    let mut buf: Vec<u32> = Vec::new();
    for _ in 0..8 {
        let ptr = if buf.is_empty() { std::ptr::null_mut() } else { buf.as_mut_ptr() as *mut c_void };
        let code = call(ptr, &mut size);
        if code == NO_ERROR.0 {
            if buf.is_empty() {
                buf = vec![0];
            }
            return Ok(buf);
        }
        if code != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(format!("Could not read the socket table (error {code})."));
        }
        // Tables grow between calls; leave some headroom.
        buf = vec![0u32; (size as usize).div_ceil(4) + 64];
        size = (buf.len() * 4) as u32;
    }
    Err("The socket table kept changing; try again.".into())
}

fn tcp_table<Row: Copy>(family: u32) -> Result<Vec<Row>, String> {
    let buf = fetch_table(|ptr, size| unsafe {
        GetExtendedTcpTable((!ptr.is_null()).then_some(ptr), size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0)
    })?;
    Ok(read_rows(&buf))
}

fn udp_table<Row: Copy>(family: u32) -> Result<Vec<Row>, String> {
    let buf = fetch_table(|ptr, size| unsafe {
        GetExtendedUdpTable((!ptr.is_null()).then_some(ptr), size, false, family, UDP_TABLE_OWNER_PID, 0)
    })?;
    Ok(read_rows(&buf))
}

fn process_names() -> HashMap<u32, String> {
    let mut names = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return names;
        };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                names.insert(entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..len]));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_and_sorts_ports() {
        let grouped = group([(8080, 7), (3000, 9), (3000, 2), (8080, 7)]);
        let flat: Vec<_> = grouped.into_iter().map(|(p, pids)| (p, pids.into_iter().collect::<Vec<_>>())).collect();
        assert_eq!(flat, vec![(3000, vec![2, 9]), (8080, vec![7])]);
    }

    #[test]
    fn strips_exe() {
        assert_eq!(strip_exe("node.exe"), "node");
        assert_eq!(strip_exe("SYSTEM.EXE"), "SYSTEM");
        assert_eq!(strip_exe("System"), "System");
    }

    #[test]
    fn port_is_network_order() {
        assert_eq!(port_of(u32::from(3000u16.to_be())), 3000);
    }

    #[test]
    fn listing_does_not_fail() {
        assert!(listening().is_ok());
    }
}
