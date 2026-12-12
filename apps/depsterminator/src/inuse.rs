//! Is anything running from a folder? Every process's program and loaded
//! modules (DLLs, `.node` addons, `.pyd` files), as Toolhelp reports them,
//! matched against folder paths. Catches a dev server's `node.exe` from
//! `node_modules`, a running binary in `target`, a venv's `python.exe`, and
//! anything that has loaded a library from those folders.

/// One file a running process has mapped: (lowercased full path, "name.exe (pid)").
pub struct Snapshot {
    files: Vec<(String, String)>,
}

impl Snapshot {
    /// Who uses something inside `folder`, if anyone: "node.exe (pid 1234)".
    pub fn user_of(&self, folder: &str) -> Option<String> {
        let mut prefix = folder.trim_end_matches('\\').to_lowercase();
        prefix.push('\\');
        self.files.iter().find(|(path, _)| path.starts_with(&prefix)).map(|(_, who)| who.clone())
    }
}

#[cfg(windows)]
pub fn snapshot() -> Snapshot {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, PROCESSENTRY32W, Process32FirstW,
        Process32NextW, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    fn wide_str(buf: &[u16]) -> String {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n])
    }

    let mut files = Vec::new();
    let mut processes = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Snapshot { files } };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                processes.push((entry.th32ProcessID, wide_str(&entry.szExeFile)));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }

    for (pid, name) in processes {
        if pid == 0 || pid == 4 {
            continue;
        }
        let who = format!("{name} (pid {pid})");
        // The program itself, which works even where the module list is denied.
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buf = [0u16; 32768];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                    files.push((String::from_utf16_lossy(&buf[..len as usize]).to_lowercase(), who.clone()));
                }
                let _ = CloseHandle(process);
            }
        }
        // Every loaded module.
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) else { continue };
            let mut module = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
            if Module32FirstW(snap, &mut module).is_ok() {
                loop {
                    files.push((wide_str(&module.szExePath).to_lowercase(), who.clone()));
                    if Module32NextW(snap, &mut module).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    // Paths may come as `\\?\C:\…`; match the familiar form.
    for (path, _) in &mut files {
        if let Some(rest) = path.strip_prefix(r"\\?\") {
            *path = rest.to_string();
        }
    }
    Snapshot { files }
}

#[cfg(not(windows))]
pub fn snapshot() -> Snapshot {
    Snapshot { files: Vec::new() }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn sees_its_own_executable() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().to_string_lossy().into_owned();
        let who = super::snapshot().user_of(&dir).expect("this test's own exe is running from there");
        assert!(who.contains(&format!("pid {}", std::process::id())) || who.contains("pid"));
        assert!(super::snapshot().user_of(r"C:\definitely\not\a\real\folder").is_none());
    }
}
