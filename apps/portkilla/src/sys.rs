//! Win32 plumbing: who owns a port, what is that process, and how to end it.

use std::collections::{BTreeSet, HashMap};
use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, NO_ERROR, ERROR_INSUFFICIENT_BUFFER};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, ReleaseCapture};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_SYSCOMMAND};
use windows::core::{HSTRING, PCWSTR, w};

#[derive(Clone, Debug)]
pub struct Owner {
    pub pid: u32,
    pub name: String,
}

impl Owner {
    /// PIDs Windows will never let you (or should never let you) terminate.
    pub fn is_protected(&self) -> bool {
        self.pid == 0 || self.pid == 4 || self.pid == unsafe { GetCurrentProcessId() }
    }
}

/// All processes with a TCP listener or a UDP socket bound to `port`.
pub fn find_owners(port: u16) -> Result<Vec<Owner>, String> {
    let mut pids = BTreeSet::new();
    for row in tcp_table::<MIB_TCPROW_OWNER_PID>(AF_INET.0 as u32)? {
        if port_of(row.dwLocalPort) == port {
            pids.insert(row.dwOwningPid);
        }
    }
    for row in tcp_table::<MIB_TCP6ROW_OWNER_PID>(AF_INET6.0 as u32)? {
        if port_of(row.dwLocalPort) == port {
            pids.insert(row.dwOwningPid);
        }
    }
    for row in udp_table::<MIB_UDPROW_OWNER_PID>(AF_INET.0 as u32)? {
        if port_of(row.dwLocalPort) == port {
            pids.insert(row.dwOwningPid);
        }
    }
    for row in udp_table::<MIB_UDP6ROW_OWNER_PID>(AF_INET6.0 as u32)? {
        if port_of(row.dwLocalPort) == port {
            pids.insert(row.dwOwningPid);
        }
    }
    if pids.is_empty() {
        return Ok(Vec::new());
    }

    let names = process_names();
    Ok(pids
        .into_iter()
        .map(|pid| {
            let name = names.get(&pid).cloned().unwrap_or_else(|| match pid {
                0 => "System Idle Process".into(),
                4 => "System".into(),
                _ => "<unknown>".into(),
            });
            Owner { pid, name }
        })
        .collect())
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
        let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .map_err(|e| friendly(&e))?;
        let result = TerminateProcess(handle, 1).map_err(|e| friendly(&e));
        if result.is_ok() {
            WaitForSingleObject(handle, 2000);
        }
        let _ = CloseHandle(handle);
        result
    }
}

/// Is this process running with an elevated (admin) token?
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Hand the active window to Windows' native move loop, exactly as if the
/// user had grabbed a real title bar. (gpui 0.2 has no `start_window_move`
/// on Windows.) Posted rather than sent so it runs outside gpui's event handler.
pub fn begin_window_drag() {
    const SC_DRAGMOVE: usize = 0xF012; // SC_MOVE | HTCAPTION
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd.is_invalid() {
            return;
        }
        let _ = ReleaseCapture();
        let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_DRAGMOVE), LPARAM(0));
    }
}

/// Relaunch this executable elevated via the UAC "runas" verb.
pub fn relaunch_as_admin() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = HSTRING::from(exe.as_os_str());
    let result = unsafe {
        ShellExecuteW(None, w!("runas"), &exe, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    // ShellExecute returns a value > 32 on success.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("Elevation was cancelled.".into())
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
    (0..count)
        .map(|i| unsafe { std::ptr::read_unaligned(first.add(i)) })
        .collect()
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
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr() as *mut c_void
        };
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
        GetExtendedTcpTable(
            (!ptr.is_null()).then_some(ptr),
            size,
            false,
            family,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    })?;
    Ok(read_rows(&buf))
}

fn udp_table<Row: Copy>(family: u32) -> Result<Vec<Row>, String> {
    let buf = fetch_table(|ptr, size| unsafe {
        GetExtendedUdpTable(
            (!ptr.is_null()).then_some(ptr),
            size,
            false,
            family,
            UDP_TABLE_OWNER_PID,
            0,
        )
    })?;
    Ok(read_rows(&buf))
}

fn process_names() -> HashMap<u32, String> {
    let mut names = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return names;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                names.insert(
                    entry.th32ProcessID,
                    String::from_utf16_lossy(&entry.szExeFile[..len]),
                );
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    names
}
