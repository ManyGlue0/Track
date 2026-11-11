//! Which AI coding CLI is running in a terminal, read from its shell's process
//! tree. CLIs that tell Track their chat through a hook (Claude Code, Codex,
//! Droid, Gemini CLI) are resumed exactly; for the rest, knowing which CLI was
//! open is enough to continue its latest chat in that folder.
//!
//! Native CLIs are known by their exe; Node-based ones (Pi, Gemini CLI, npm
//! installs of others) run as `node <their package>\…`, so their command line
//! names the package.

use std::collections::HashMap;
use std::ffi::c_void;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// Every process on the machine: pid → (parent pid, exe name in lowercase).
pub struct Snapshot(HashMap<u32, (u32, String)>);

impl Snapshot {
    pub fn take() -> Option<Self> {
        let mut procs = HashMap::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut e) != 0 {
                loop {
                    let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                    let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                    procs.insert(e.th32ProcessID, (e.th32ParentProcessID, name));
                    if Process32NextW(snap, &mut e) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        Some(Self(procs))
    }

    fn children(&self, pid: u32) -> impl Iterator<Item = (u32, &str)> + '_ {
        // A pid is reused only after its process is gone; a "child" whose
        // parent pid is itself would loop.
        self.0.iter().filter(move |(c, (p, _))| *p == pid && **c != pid).map(|(c, (_, n))| (*c, n.as_str()))
    }
}

/// The CLI running somewhere under `shell_pid` (the shell's descendants, a few
/// levels deep: shims like `pi.cmd` → `node`), by its `tool` id.
pub fn cli_under(snap: &Snapshot, shell_pid: u32) -> Option<&'static str> {
    let mut level = vec![shell_pid];
    for _ in 0..5 {
        let mut next = Vec::new();
        for pid in level {
            for (child, name) in snap.children(pid) {
                if let Some(tool) = by_exe(name) {
                    return Some(tool);
                }
                if name == "node.exe" || name == "bun.exe" {
                    if let Some(tool) = command_line(child).as_deref().and_then(by_command_line) {
                        return Some(tool);
                    }
                }
                next.push(child);
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    None
}

fn by_exe(name: &str) -> Option<&'static str> {
    Some(match name.trim_end_matches(".exe") {
        "claude" => "claude",
        "codex" => "codex",
        "droid" => "droid",
        "gemini" => "gemini",
        "opencode" => "opencode",
        "agy" => "antigravity",
        "pi" => "pi",
        _ => return None,
    })
}

/// A Node or Bun command line → the CLI whose package it runs.
fn by_command_line(cmd: &str) -> Option<&'static str> {
    let cmd = cmd.to_lowercase().replace('/', "\\");
    const PACKAGES: [(&str, &str); 7] = [
        ("\\@mariozechner\\pi-coding-agent\\", "pi"),
        ("\\@google\\gemini-cli", "gemini"),
        ("\\@anthropic-ai\\claude-code\\", "claude"),
        ("\\@openai\\codex\\", "codex"),
        ("\\opencode-ai\\", "opencode"),
        ("\\@opencode\\", "opencode"),
        ("\\node_modules\\droid\\", "droid"),
    ];
    PACKAGES.iter().find(|(marker, _)| cmd.contains(marker)).map(|(_, tool)| *tool)
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(process: HANDLE, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

/// A process's full command line (Windows 8.1+), or None when it can't be read.
fn command_line(pid: u32) -> Option<String> {
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut needed = 0u32;
        NtQueryInformationProcess(h, PROCESS_COMMAND_LINE_INFORMATION, std::ptr::null_mut(), 0, &mut needed);
        let mut result = None;
        if needed > 0 && needed < 1 << 20 {
            // UNICODE_STRING { u16 Length, u16 MaximumLength, *u16 Buffer } then the text.
            let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
            if NtQueryInformationProcess(h, PROCESS_COMMAND_LINE_INFORMATION, buf.as_mut_ptr().cast(), needed, &mut needed) >= 0 {
                let base = buf.as_ptr().cast::<u8>();
                let len = *base.cast::<u16>() as usize / 2;
                let text = *base.add(8).cast::<*const u16>();
                if !text.is_null() {
                    result = Some(String::from_utf16_lossy(std::slice::from_raw_parts(text, len)));
                }
            }
        }
        CloseHandle(h);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_clis_by_exe_and_package() {
        assert_eq!(by_exe("droid.exe"), Some("droid"));
        assert_eq!(by_exe("agy.exe"), Some("antigravity"));
        assert_eq!(by_exe("pwsh.exe"), None);
        assert_eq!(
            by_command_line(r#""C:\Program Files\nodejs\node.exe" "C:\Users\a\AppData\Roaming\npm\node_modules\@mariozechner\pi-coding-agent\dist\cli.js""#),
            Some("pi")
        );
        assert_eq!(by_command_line("node C:/x/node_modules/@google/gemini-cli/dist/index.js"), Some("gemini"));
        assert_eq!(by_command_line(r"node C:\x\node_modules\android-tools\cli.js"), None);
    }

    #[test]
    fn reads_its_own_command_line() {
        let me = command_line(std::process::id()).expect("own command line");
        assert!(me.to_lowercase().contains("track"), "{me}");
    }
}
