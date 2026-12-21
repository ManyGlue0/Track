//! Hooks for AI coding CLIs. Claude Code and Droid share one hook format
//! (`hooks.<Event>[].hooks[].command` in their settings.json), where Track adds
//! `track.exe --hook <event>` (or `<tool>:<event>` for Droid) to their session,
//! prompt, notification, tool and stop events. Grok Build and Copilot CLI load
//! every file in a hooks folder, so Track writes its own `track.json` there.
//! That process (see `run_client`) finds which Track terminal it's in from the
//! environment the terminal was started with, reports to Track's loopback
//! listener and exits at once. Outside Track it does nothing.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::settings::write_atomic;

/// Claude Code event → the name Track's listener knows it by. SessionStart and
/// SessionEnd tell Track which chat runs in a terminal, so it can resume it.
/// PostToolUse says Claude is at work again after you answered a permission
/// prompt (nothing else does until it stops). Droid and Grok Build use the
/// same names.
const CLAUDE_EVENTS: &[(&str, &str)] = &[
    ("SessionStart", "session-start"),
    ("UserPromptSubmit", "prompt"),
    ("Notification", "notification"),
    ("PostToolUse", "tool-done"),
    ("Stop", "stop"),
    ("SessionEnd", "session-end"),
];

/// Gemini CLI's names for the same moments (only to take an old hook out).
const GEMINI_EVENTS: &[(&str, &str)] = &[
    ("SessionStart", "session-start"),
    ("BeforeAgent", "prompt"),
    ("Notification", "notification"),
    ("AfterTool", "tool-done"),
    ("AfterAgent", "stop"),
    ("SessionEnd", "session-end"),
];

/// Copilot CLI's names (camelCase ones send camelCase fields: `sessionId`).
const COPILOT_EVENTS: &[(&str, &str)] = &[
    ("sessionStart", "session-start"),
    ("userPromptSubmitted", "prompt"),
    ("notification", "notification"),
    ("postToolUse", "tool-done"),
    ("agentStop", "stop"),
    ("sessionEnd", "session-end"),
];

#[derive(PartialEq)]
enum Format {
    /// Entries merged into the CLI's settings.json, next to the user's own.
    Settings,
    /// Track's own `hooks/track.json` in Grok Build's folder (Claude's format,
    /// with the program and its arguments apart, so no shell runs it).
    GrokFile,
    /// Track's own `hooks/track.json` in Copilot CLI's folder.
    CopilotFile,
}

/// A CLI that takes Track's hook.
pub struct Agent {
    /// "claude" | "droid" | "grok" | "copilot": the `tool` of the chats it reports.
    pub id: &'static str,
    /// As people know it, for messages.
    pub name: &'static str,
    events: &'static [(&'static str, &'static str)],
    /// Seconds (Gemini CLI's were in ms).
    timeout: u64,
    format: Format,
}

pub const AGENTS: [Agent; 4] = [
    Agent { id: "claude", name: "Claude Code", events: CLAUDE_EVENTS, timeout: 5, format: Format::Settings },
    Agent { id: "droid", name: "Droid", events: CLAUDE_EVENTS, timeout: 5, format: Format::Settings },
    Agent { id: "grok", name: "Grok Build", events: CLAUDE_EVENTS, timeout: 5, format: Format::GrokFile },
    Agent { id: "copilot", name: "Copilot CLI", events: COPILOT_EVENTS, timeout: 5, format: Format::CopilotFile },
];

/// Gemini CLI stopped serving most people in June 2026; Track no longer offers
/// its hook and takes an installed one out.
const GEMINI: Agent = Agent { id: "gemini", name: "Gemini CLI", events: GEMINI_EVENTS, timeout: 5000, format: Format::Settings };

pub fn agent(id: &str) -> Result<&'static Agent, String> {
    AGENTS.iter().find(|a| a.id == id).ok_or_else(|| format!("Track doesn't know {id}"))
}

/// The event name Track's listener gets. Grok Build also runs the hooks in
/// Claude Code's settings.json (and the Cursor CLI's hooks.json): those
/// reports are Grok's, told apart by the variables Grok gives every hook.
fn reported_as(event: &str, grok: bool) -> String {
    if !grok || event.starts_with("grok:") {
        return event.to_string();
    }
    let base = event.split_once(':').map_or(event, |(_, e)| e);
    format!("grok:{base}")
}

/// Runs as `track.exe --hook <event> [args…]`. Always exits 0: a hook must never
/// get in the agent's way.
///
/// Claude Code sends its event as JSON on stdin. Codex calls its `notify`
/// program with the JSON as the last argument; Track's Codex entry is
/// `--hook codex --then <the previous notify program…>`, and that program is
/// started too, so whatever was set up before keeps working.
pub fn run_client(event: &str, rest: &[String]) -> i32 {
    let mut body = Vec::new();
    if event == "codex" {
        let json = rest.last().filter(|a| a.trim_start().starts_with('{')).cloned().unwrap_or_default();
        if let Some(then) = rest.iter().position(|a| a == "--then") {
            let chain: Vec<&String> = rest[then + 1..].iter().filter(|a| **a != json).collect();
            if let Some((prog, args)) = chain.split_first() {
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new(prog.as_str())
                    .args(args.iter().map(|a| a.as_str()))
                    .arg(&json)
                    .creation_flags(0x0800_0000)
                    .spawn();
            }
        }
        body = json.into_bytes();
    }
    let event = reported_as(event, std::env::var_os("GROK_HOOK_EVENT").is_some());
    let event = event.as_str();
    let term = std::env::var("TRACK_TERM").unwrap_or_default();
    let port = std::env::var("TRACK_PORT").ok().and_then(|p| p.parse::<u16>().ok());
    let (Some(port), false) = (port, term.is_empty()) else { return 0 };
    // Gemini CLI reads a hook's stdout as JSON: an empty object changes nothing.
    if event.starts_with("gemini:") {
        print!("{{}}");
    }
    let safe = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':');
    if !safe(&term) || !safe(event) {
        return 0;
    }
    if event != "codex" {
        let _ = std::io::stdin().take(256 * 1024).read_to_end(&mut body);
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(800)) {
        let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
        let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
        let head = format!(
            "POST /hook/{event}?term={term} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        if s.write_all(head.as_bytes()).is_ok() && s.write_all(&body).is_ok() {
            let mut sink = [0u8; 256];
            let _ = s.read(&mut sink);
        }
    }
    0
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// The CLI's own folder: where it keeps its settings, whose existence says it
/// has been set up here.
fn config_dir(agent: &Agent) -> Option<PathBuf> {
    let from_env = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
    match agent.id {
        "claude" => from_env("CLAUDE_CONFIG_DIR").or_else(|| home().map(|h| h.join(".claude"))),
        "droid" => home().map(|h| h.join(".factory")),
        "gemini" => home().map(|h| h.join(".gemini")),
        "grok" => from_env("GROK_HOME").or_else(|| home().map(|h| h.join(".grok"))),
        "copilot" => from_env("COPILOT_HOME").or_else(|| home().map(|h| h.join(".copilot"))),
        _ => None,
    }
}

/// The file Track edits (settings.json) or owns (hooks/track.json).
fn settings_path(agent: &Agent) -> Option<PathBuf> {
    let dir = config_dir(agent)?;
    Some(match agent.format {
        Format::Settings => dir.join("settings.json"),
        Format::GrokFile | Format::CopilotFile => dir.join("hooks").join("track.json"),
    })
}

/// The whole of Track's own hook file, for the CLIs that load one.
fn own_file(agent: &Agent) -> Value {
    let mut hooks = Map::new();
    for (event, name) in agent.events {
        let event_arg = format!("{}:{name}", agent.id);
        let entry = match agent.format {
            Format::CopilotFile => json!({ "type": "command", "exec": exe_path(), "args": ["--hook", event_arg], "timeoutSec": agent.timeout }),
            _ => json!({ "hooks": [{ "type": "command", "command": exe_path(), "args": ["--hook", event_arg], "timeout": agent.timeout }] }),
        };
        hooks.insert((*event).into(), json!([entry]));
    }
    match agent.format {
        Format::CopilotFile => json!({ "version": 1, "hooks": hooks }),
        _ => json!({ "hooks": hooks }),
    }
}

fn exe_path() -> String {
    // Forward slashes read the same in cmd and in Git Bash, which Claude Code
    // may use to run hooks on Windows.
    std::env::current_exe().map(|p| p.display().to_string().replace('\\', "/")).unwrap_or_default()
}

/// Claude Code's entries keep their plain event names (as installed before
/// other CLIs joined); the others say whose they are.
fn command_for(agent: &Agent, event: &str) -> String {
    match agent.id {
        "claude" => format!("\"{}\" --hook {event}", exe_path()),
        id => format!("\"{}\" --hook {id}:{event}", exe_path()),
    }
}

/// `"…/track.exe" --hook …` (any Track exe: an installed copy, a dev build).
fn is_ours(cmd: &str) -> bool {
    let cmd = cmd.to_lowercase();
    let Some(end) = cmd.find(".exe\" --hook ") else { return false };
    let exe = &cmd[..end];
    exe[exe.rfind(['/', '\\', '"']).map_or(0, |i| i + 1)..].starts_with("track")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookStatus {
    /// "missing" (Claude Code isn't set up here), "off", "on", "outdated"
    /// (installed for another copy of Track) or "error".
    pub state: String,
    pub path: String,
    pub message: Option<String>,
}

fn read_settings(agent: &Agent) -> Result<(PathBuf, Value), String> {
    let path = settings_path(agent).ok_or("Couldn't find your user folder")?;
    let value = match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => json!({}),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{}'s settings.json isn't valid JSON ({e}). Fix it, then try again.", agent.name))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.to_string()),
    };
    Ok((path, value))
}

/// Every command string in `hooks.<event>[].hooks[].command`.
fn commands(settings: &Value, event: &str) -> Vec<String> {
    settings
        .pointer(&format!("/hooks/{event}"))
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .filter_map(|g| g.get("hooks").and_then(Value::as_array))
                .flatten()
                .filter_map(|h| h.get("command").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn status(agent: &Agent) -> HookStatus {
    let path = settings_path(agent).map(|p| p.display().to_string()).unwrap_or_default();
    let set_up = config_dir(agent).is_some_and(|d| d.is_dir());
    if agent.format != Format::Settings {
        return own_file_status(agent, path, set_up);
    }
    match read_settings(agent) {
        Err(message) => HookStatus { state: "error".into(), path, message: Some(message) },
        Ok((_, settings)) => {
            let ours: Vec<Vec<String>> = agent
                .events
                .iter()
                .map(|(ev, _)| commands(&settings, ev).into_iter().filter(|c| is_ours(c)).collect())
                .collect();
            let state = if ours.iter().all(|c| c.is_empty()) {
                if set_up { "off" } else { "missing" }
            } else if agent.events.iter().zip(&ours).all(|((_, name), cmds)| cmds.iter().any(|c| *c == command_for(agent, name))) {
                "on"
            } else {
                "outdated"
            };
            HookStatus { state: state.into(), path, message: None }
        }
    }
}

/// Removes Track's hook entries, leaving everything else as it was.
fn strip(settings: &mut Value, agent: &Agent) {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return };
    for (event, _) in agent.events {
        let Some(groups) = hooks.get_mut(*event).and_then(Value::as_array_mut) else { continue };
        for g in groups.iter_mut() {
            if let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                list.retain(|h| !h.get("command").and_then(Value::as_str).is_some_and(is_ours));
            }
        }
        groups.retain(|g| g.get("hooks").and_then(Value::as_array).is_none_or(|l| !l.is_empty()));
        if groups.is_empty() {
            hooks.remove(*event);
        }
    }
    if hooks.is_empty() {
        if let Some(obj) = settings.as_object_mut() {
            obj.remove("hooks");
        }
    }
}

/// Track's own file: there and as this copy of Track writes it ("on"), there
/// from another copy ("outdated"), or not there.
fn own_file_status(agent: &Agent, path: String, set_up: bool) -> HookStatus {
    let state = match std::fs::read_to_string(&path) {
        Ok(text) => {
            if serde_json::from_str::<Value>(&text).ok() == Some(own_file(agent)) {
                "on"
            } else {
                "outdated"
            }
        }
        Err(_) if set_up => "off",
        Err(_) => "missing",
    };
    HookStatus { state: state.into(), path, message: None }
}

pub fn install(agent: &Agent) -> Result<HookStatus, String> {
    if agent.format != Format::Settings {
        let path = settings_path(agent).ok_or("Couldn't find your user folder")?;
        write(&path, &own_file(agent), agent)?;
        return Ok(status(agent));
    }
    let (path, mut settings) = read_settings(agent)?;
    if !settings.is_object() {
        return Err(format!("{}'s settings.json isn't an object", agent.name));
    }
    strip(&mut settings, agent);
    let obj = settings.as_object_mut().unwrap();
    let hooks = obj.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    if !hooks.is_object() {
        *hooks = Value::Object(Map::new());
    }
    let hooks = hooks.as_object_mut().unwrap();
    for (event, name) in agent.events {
        let entry = json!({ "hooks": [{ "type": "command", "command": command_for(agent, name), "timeout": agent.timeout }] });
        match hooks.get_mut(*event).and_then(Value::as_array_mut) {
            Some(groups) => groups.push(entry),
            None => {
                hooks.insert((*event).into(), json!([entry]));
            }
        }
    }
    write(&path, &settings, agent)?;
    Ok(status(agent))
}

pub fn remove(agent: &Agent) -> Result<HookStatus, String> {
    if agent.format != Format::Settings {
        if let Some(path) = settings_path(agent).filter(|p| p.exists()) {
            std::fs::remove_file(&path).map_err(|e| format!("Couldn't remove Track's {} hook: {e}", agent.name))?;
        }
        return Ok(status(agent));
    }
    let (path, mut settings) = read_settings(agent)?;
    strip(&mut settings, agent);
    if path.exists() {
        write(&path, &settings, agent)?;
    }
    Ok(status(agent))
}

fn write(path: &PathBuf, settings: &Value, agent: &Agent) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())? + "\n";
    write_atomic(path, &text).map_err(|e| format!("Couldn't write {}'s settings: {e}", agent.name))
}

/// Track moved (an update, a new install folder) or gained events: point every
/// installed hook at this copy.
pub fn refresh_if_installed() {
    if matches!(status(&GEMINI).state.as_str(), "on" | "outdated") {
        if let Err(e) = remove(&GEMINI) {
            eprintln!("hook: couldn't take the Gemini CLI hook out: {e}");
        }
    }
    for agent in &AGENTS {
        if status(agent).state == "outdated" {
            if let Err(e) = install(agent) {
                eprintln!("hook: couldn't update the {} hook: {e}", agent.name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_keeps_other_hooks() {
        let mut s = json!({
            "model": "x",
            "hooks": {
                "Stop": [
                    { "hooks": [{ "type": "command", "command": "\"C:/T/track.exe\" --hook stop" }] },
                    { "hooks": [{ "type": "command", "command": "say done" }] }
                ],
                "Notification": [{ "hooks": [{ "type": "command", "command": "\"C:/T/track.exe\" --hook notification" }] }]
            }
        });
        strip(&mut s, &AGENTS[0]);
        assert_eq!(s, json!({ "model": "x", "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }] } }));
    }

    #[test]
    fn installs_and_removes_in_each_cli() {
        // A throwaway user folder: the real ~/.factory, ~/.grok, ~/.copilot
        // and ~/.gemini stay untouched.
        let home = std::env::temp_dir().join(format!("track-hook-test-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".gemini")).unwrap();
        std::fs::create_dir_all(home.join(".grok")).unwrap();
        std::env::set_var("USERPROFILE", &home);
        std::env::set_var("GROK_HOME", home.join(".grok"));
        std::env::set_var("COPILOT_HOME", home.join(".copilot"));
        std::env::set_var("CLAUDE_CONFIG_DIR", home.join(".claude"));
        for agent in &AGENTS[1..] {
            assert!(settings_path(agent).unwrap().starts_with(&home));
            assert_eq!(install(agent).unwrap().state, "on", "{}", agent.name);
            let written: Value = serde_json::from_str(&std::fs::read_to_string(settings_path(agent).unwrap()).unwrap()).unwrap();
            for (event, name) in agent.events {
                let n = match agent.format {
                    Format::Settings => commands(&written, event).len(),
                    _ => written["hooks"][*event].as_array().map_or(0, |a| a.len()),
                };
                assert_eq!(n, 1, "{} {event}", agent.name);
                if agent.format != Format::Settings {
                    assert!(written.to_string().contains(&format!("{}:{name}", agent.id)));
                }
            }
            assert_eq!(remove(agent).unwrap().state, "off", "{}", agent.name);
            assert!(!settings_path(agent).unwrap().exists() || agent.format == Format::Settings);
        }
        // An old Gemini CLI hook comes out; the user's own settings stay.
        std::fs::write(home.join(".gemini").join("settings.json"), r#"{ "general": { "vimMode": true } }"#).unwrap();
        install(&GEMINI).unwrap();
        refresh_if_installed();
        let gemini: Value = serde_json::from_str(&std::fs::read_to_string(home.join(".gemini").join("settings.json")).unwrap()).unwrap();
        assert_eq!(gemini, json!({ "general": { "vimMode": true } }));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn commands_say_whose_they_are() {
        assert!(command_for(&AGENTS[0], "stop").ends_with("\" --hook stop"));
        assert!(command_for(&AGENTS[1], "stop").ends_with("\" --hook droid:stop"));
        assert!(is_ours(r#""C:/T/track.exe" --hook gemini:prompt"#));
    }

    #[test]
    fn grok_reports_through_other_clis_hooks_as_grok() {
        assert_eq!(reported_as("stop", true), "grok:stop");
        assert_eq!(reported_as("droid:prompt", true), "grok:prompt");
        assert_eq!(reported_as("grok:stop", true), "grok:stop");
        assert_eq!(reported_as("stop", false), "stop");
        assert_eq!(reported_as("codex", false), "codex");
    }
}
// ---- Codex -----------------------------------------------------------------------

/// Codex's config: `notify` runs one program per finished turn.
fn codex_config() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("CODEX_HOME") {
        return Some(PathBuf::from(home).join("config.toml"));
    }
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".codex").join("config.toml"))
}

fn exe_native() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

fn read_notify(doc: &toml_edit::DocumentMut) -> Vec<String> {
    doc.get("notify")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn is_ours_notify(notify: &[String]) -> bool {
    notify.first().is_some_and(|p| p.to_lowercase().ends_with("track.exe")) && notify.get(1).map(String::as_str) == Some("--hook")
}

/// What ran before Track joined in (kept and called after Track).
fn chained(notify: &[String]) -> Vec<String> {
    if is_ours_notify(notify) {
        notify.iter().position(|a| a == "--then").map(|i| notify[i + 1..].to_vec()).unwrap_or_default()
    } else {
        notify.to_vec()
    }
}

fn read_codex() -> Result<(PathBuf, toml_edit::DocumentMut), String> {
    let path = codex_config().ok_or("Couldn't find your user folder")?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let doc = text.parse::<toml_edit::DocumentMut>().map_err(|e| format!("Codex's config.toml doesn't parse ({e})"))?;
    Ok((path, doc))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexStatus {
    /// "missing" (no Codex here), "off", "on", "outdated", "error".
    pub state: String,
    /// The program Codex already notifies, which Track keeps calling.
    pub chained: Option<String>,
    pub message: Option<String>,
}

pub fn codex_status() -> CodexStatus {
    let installed = codex_config().and_then(|p| p.parent().map(|d| d.is_dir())).unwrap_or(false);
    match read_codex() {
        Err(message) => CodexStatus { state: "error".into(), chained: None, message: Some(message) },
        Ok((_, doc)) => {
            let notify = read_notify(&doc);
            let chain = chained(&notify);
            let state = if is_ours_notify(&notify) {
                if notify[0].eq_ignore_ascii_case(&exe_native()) { "on" } else { "outdated" }
            } else if installed {
                "off"
            } else {
                "missing"
            };
            let chained = chain.first().map(|p| {
                Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone())
            });
            CodexStatus { state: state.into(), chained, message: None }
        }
    }
}

pub fn codex_install() -> Result<CodexStatus, String> {
    let (path, mut doc) = read_codex()?;
    let chain = chained(&read_notify(&doc));
    let mut notify = toml_edit::Array::new();
    for part in [exe_native(), "--hook".into(), "codex".into()] {
        notify.push(part);
    }
    if !chain.is_empty() {
        notify.push("--then");
        for part in chain {
            notify.push(part);
        }
    }
    doc["notify"] = toml_edit::value(notify);
    write_text(&path, &doc.to_string())?;
    Ok(codex_status())
}

pub fn codex_remove() -> Result<CodexStatus, String> {
    let (path, mut doc) = read_codex()?;
    let notify = read_notify(&doc);
    if !is_ours_notify(&notify) {
        return Ok(codex_status());
    }
    let chain = chained(&notify);
    if chain.is_empty() {
        doc.remove("notify");
    } else {
        let mut arr = toml_edit::Array::new();
        for part in chain {
            arr.push(part);
        }
        doc["notify"] = toml_edit::value(arr);
    }
    write_text(&path, &doc.to_string())?;
    Ok(codex_status())
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    write_atomic(path, text).map_err(|e| format!("Couldn't write Codex's config: {e}"))
}

pub fn codex_refresh_if_installed() {
    if codex_status().state == "outdated" {
        if let Err(e) = codex_install() {
            eprintln!("hook: couldn't update the Codex hook: {e}");
        }
    }
}

#[cfg(test)]
mod codex_tests {
    use super::*;

    #[test]
    fn chaining() {
        let theirs = vec![r"C:\x\computer-use.exe".to_string(), "turn-ended".into()];
        assert_eq!(chained(&theirs), theirs);
        let ours = vec![r"C:\T\track.exe".to_string(), "--hook".into(), "codex".into(), "--then".into(), r"C:\x\computer-use.exe".into(), "turn-ended".into()];
        assert!(is_ours_notify(&ours));
        assert_eq!(chained(&ours), theirs);
    }
}
