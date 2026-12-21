//! Which AI coding CLI is running in a terminal, read from its shell's process
//! tree, with the flags it was started with. CLIs that tell Track their chat
//! through a hook (Claude Code, Codex, Droid, Grok Build, Copilot CLI) are
//! resumed exactly; for the rest, knowing which CLI was open is enough to
//! continue its latest chat in that folder.
//!
//! Native CLIs are known by their exe; Node- and Bun-based ones (Pi, Qwen Code,
//! npm installs of others) run as `node <their package>\…`, so their command
//! line names the package.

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

/// An AI CLI found in a terminal: its `tool` id and the arguments it was
/// started with (after the exe, or after the script for Node and Bun).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub tool: &'static str,
    pub args: Vec<String>,
}

/// The CLI running somewhere under `shell_pid` (the shell's descendants, a few
/// levels deep: shims like `pi.cmd` → `node`).
pub fn cli_under(snap: &Snapshot, shell_pid: u32) -> Option<Found> {
    let mut level = vec![shell_pid];
    for _ in 0..5 {
        let mut next = Vec::new();
        for pid in level {
            for (child, name) in snap.children(pid) {
                if let Some(tool) = by_exe(name) {
                    let args = command_line(child).map(|c| split_args(&c).into_iter().skip(1).collect()).unwrap_or_default();
                    return Some(Found { tool, args });
                }
                if name == "node.exe" || name == "bun.exe" {
                    if let Some(found) = command_line(child).as_deref().and_then(by_command_line) {
                        return Some(found);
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
        // Grok Build also installs itself as `agent`, the Cursor CLI's name.
        "grok" | "agent" => "grok",
        "copilot" => "copilot",
        "opencode" => "opencode",
        "agy" => "antigravity",
        "pi" => "pi",
        "omp" => "omp",
        "qwen" => "qwen",
        "kimi" => "kimi",
        "kilo" | "kilocode" => "kilo",
        "vibe" => "vibe",
        _ => return None,
    })
}

/// Node or Bun package folder → the CLI it is.
const PACKAGES: [(&str, &str); 11] = [
    ("\\@mariozechner\\pi-coding-agent\\", "pi"),
    ("\\@oh-my-pi\\pi-coding-agent\\", "omp"),
    ("\\@google\\gemini-cli", "gemini"),
    ("\\@anthropic-ai\\claude-code\\", "claude"),
    ("\\@openai\\codex\\", "codex"),
    ("\\@github\\copilot\\", "copilot"),
    ("\\@qwen-code\\qwen-code\\", "qwen"),
    ("\\@kilocode\\cli\\", "kilo"),
    ("\\opencode-ai\\", "opencode"),
    ("\\@opencode\\", "opencode"),
    ("\\node_modules\\droid\\", "droid"),
];

/// A Node or Bun command line → the CLI whose package it runs, with the
/// arguments after its script.
fn by_command_line(cmd: &str) -> Option<Found> {
    let args = split_args(cmd);
    let norm = |a: &str| a.to_lowercase().replace('/', "\\");
    for (i, arg) in args.iter().enumerate().skip(1) {
        let a = norm(arg);
        if let Some((_, tool)) = PACKAGES.iter().find(|(marker, _)| a.contains(marker)) {
            return Some(Found { tool, args: args[i + 1..].to_vec() });
        }
    }
    None
}

/// A Windows command line split into arguments, by the rules programs built
/// with the C runtime use (quotes group, `\"` is a quote, `""` inside quotes
/// is one).
pub fn split_args(cmd: &str) -> Vec<String> {
    let chars: Vec<char> = cmd.chars().collect();
    let (mut args, mut cur, mut quoted, mut started) = (Vec::new(), String::new(), false, false);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let mut n = 0;
            while i < chars.len() && chars[i] == '\\' {
                n += 1;
                i += 1;
            }
            started = true;
            if chars.get(i) == Some(&'"') {
                cur.extend(std::iter::repeat_n('\\', n / 2));
                if n % 2 == 1 {
                    cur.push('"');
                    i += 1;
                }
            } else {
                cur.extend(std::iter::repeat_n('\\', n));
            }
            continue;
        }
        if c == '"' {
            if quoted && chars.get(i + 1) == Some(&'"') {
                cur.push('"');
                i += 2;
            } else {
                quoted = !quoted;
                i += 1;
            }
            started = true;
            continue;
        }
        if (c == ' ' || c == '\t') && !quoted {
            if started {
                args.push(std::mem::take(&mut cur));
                started = false;
            }
            i += 1;
            continue;
        }
        cur.push(c);
        started = true;
        i += 1;
    }
    if started {
        args.push(cur);
    }
    args
}

/// Each CLI with a card in Settings, by the commands that start it.
const COMMANDS: [(&str, &[&str]); 13] = [
    ("claude", &["claude"]),
    ("codex", &["codex"]),
    ("droid", &["droid"]),
    ("grok", &["grok"]),
    ("copilot", &["copilot"]),
    ("opencode", &["opencode"]),
    ("pi", &["pi"]),
    ("omp", &["omp"]),
    ("antigravity", &["agy"]),
    ("qwen", &["qwen"]),
    ("kimi", &["kimi"]),
    ("kilo", &["kilo", "kilocode"]),
    ("vibe", &["vibe"]),
];

/// The CLIs a new terminal could start: their command is on the user's PATH
/// as it is now (an install since Track started counts).
pub fn installed() -> Vec<&'static str> {
    let env = crate::shells::fresh_env();
    let get = |k: &str| env.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
    let path = get("PATH").or_else(|| std::env::var("PATH").ok()).unwrap_or_default();
    let dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path).filter(|d| !d.as_os_str().is_empty()).collect();
    const EXTS: [&str; 4] = [".exe", ".cmd", ".ps1", ".bat"];
    COMMANDS
        .iter()
        .filter(|(_, names)| names.iter().any(|n| dirs.iter().any(|d| EXTS.iter().any(|e| d.join(format!("{n}{e}")).is_file()))))
        .map(|(tool, _)| *tool)
        .collect()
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
        assert_eq!(by_exe("agent.exe"), Some("grok"));
        assert_eq!(by_exe("pwsh.exe"), None);
        let pi = by_command_line(r#""C:\Program Files\nodejs\node.exe" "C:\Users\a\AppData\Roaming\npm\node_modules\@mariozechner\pi-coding-agent\dist\cli.js""#);
        assert_eq!(pi, Some(Found { tool: "pi", args: vec![] }));
        let qwen = by_command_line(r#"node --no-warnings C:/x/node_modules/@qwen-code/qwen-code/cli.js -m qwen3 --yolo"#).unwrap();
        assert_eq!((qwen.tool, qwen.args), ("qwen", vec!["-m".to_string(), "qwen3".into(), "--yolo".into()]));
        assert_eq!(by_command_line(r"bun C:\b\node_modules\@oh-my-pi\pi-coding-agent\dist\cli.js").map(|f| f.tool), Some("omp"));
        assert_eq!(by_command_line(r"node C:\x\node_modules\android-tools\cli.js"), None);
    }

    #[test]
    fn splits_like_the_c_runtime() {
        assert_eq!(split_args(r#"claude --model opus "fix the bug""#), ["claude", "--model", "opus", "fix the bug"]);
        assert_eq!(split_args(r#""C:\Program Files\x.exe"  a"b c"d "#), [r"C:\Program Files\x.exe", "ab cd"]);
        assert_eq!(split_args(r#"x "a \"q\" b" c:\dir\ "e\\""#), ["x", r#"a "q" b"#, r"c:\dir\", r"e\"]);
        assert_eq!(split_args(r#"x """#), ["x", ""]);
    }

    #[test]
    fn reads_its_own_command_line() {
        let me = command_line(std::process::id()).expect("own command line");
        assert!(me.to_lowercase().contains("track"), "{me}");
    }
}
