/** Live terminals. Each xterm instance lives here, outside React, for as long
 *  as its terminal exists: switching screens or moving a terminal only moves
 *  its element between cells, so nothing is redrawn from scratch and nothing
 *  is lost. With GPU rendering on, only terminals on screen hold a WebGL
 *  context (browsers cap them). */

import { Channel } from "@tauri-apps/api/core";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { openUrl } from "@tauri-apps/plugin-opener";
import { resumeLine } from "./agents";
import { listen } from "@tauri-apps/api/event";
import { FitAddon } from "@xterm/addon-fit";
import { LigaturesAddon } from "@xterm/addon-ligatures";
import { SearchAddon } from "@xterm/addon-search";
import { SerializeAddon } from "@xterm/addon-serialize";
import { UnicodeGraphemesAddon } from "@xterm/addon-unicode-graphemes";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal, type ITerminalOptions } from "@xterm/xterm";
import { api, type Settings } from "./api";
import { freshTerms, useStore } from "./store";
import { fontStack, terminalTheme } from "./themes";

interface Entry {
  id: string;
  term: Terminal;
  fit: FitAddon;
  search: SearchAddon;
  serialize: SerializeAddon;
  /** Printed something since its output was last saved. */
  dirty: boolean;
  host: HTMLDivElement;
  webgl: WebglAddon | null;
  /** WebGL failed for this terminal; stay on the DOM renderer. */
  noWebgl: boolean;
  opened: boolean;
  started: boolean;
  resizeTimer: number;
  ptySize: { cols: number; rows: number };
}

const entries = new Map<string, Entry>();

function isDark(): boolean {
  const s = useStore.getState();
  const theme = s.settings?.theme ?? "system";
  return theme === "dark" || (theme === "system" && s.systemDark);
}

function options(s: Settings | null): ITerminalOptions {
  return {
    allowProposedApi: true,
    allowTransparency: true,
    fontFamily: fontStack(s?.fontFamily),
    fontSize: s?.fontSize ?? 13,
    lineHeight: s?.lineHeight ?? 1.2,
    cursorStyle: s?.cursorStyle ?? "bar",
    cursorBlink: s?.cursorBlink ?? true,
    cursorInactiveStyle: "outline",
    cursorWidth: 2,
    scrollback: s?.scrollback ?? 10000,
    theme: terminalTheme(isDark()),
    windowsPty: { backend: "conpty", buildNumber: 26100 },
    // Pastel backgrounds (pwsh paints folders on ANSI blue) would wash out
    // white text: xterm darkens or lightens text only where it'd be unreadable.
    minimumContrastRatio: 3,
    rescaleOverlappingGlyphs: true,
    customGlyphs: true,
    smoothScrollDuration: 0,
    fastScrollSensitivity: 5,
    rightClickSelectsWord: false,
    altClickMovesCursor: true,
    scrollOnUserInput: true,
  };
}

/** Terminals whose shell started since Track opened. Their first start shows
 *  what they printed last time; a restart keeps what's already on screen. */
const shown = new Set<string>();

export function get(id: string): Terminal | undefined {
  return entries.get(id)?.term;
}

/** This terminal's text size: its own (Ctrl+scroll) or the one in Settings. */
function sizeFor(id: string): number {
  const st = useStore.getState();
  return st.ws.terms[id]?.fontSize ?? st.settings?.fontSize ?? 13;
}

function ensure(id: string): Entry {
  const existing = entries.get(id);
  if (existing) return existing;
  const term = new Terminal({ ...options(useStore.getState().settings), fontSize: sizeFor(id) });
  const fit = new FitAddon();
  const search = new SearchAddon({ highlightLimit: 2000 });
  const serialize = new SerializeAddon();
  term.loadAddon(fit);
  term.loadAddon(search);
  term.loadAddon(serialize);
  // Emoji as one character each, like Windows Terminal: a heart with its
  // emoji selector, a skin tone, a family joined by ZWJ take two cells.
  term.loadAddon(new UnicodeGraphemesAddon());
  term.loadAddon(
    new WebLinksAddon((event, uri) => {
      // Like an editor: Ctrl+click opens, a plain click stays a click.
      if (event.ctrlKey) void openUrl(uri);
    }),
  );
  const host = document.createElement("div");
  host.className = "xterm-host";
  const entry: Entry = {
    id,
    term,
    fit,
    search,
    serialize,
    dirty: false,
    host,
    webgl: null,
    noWebgl: false,
    opened: false,
    started: false,
    resizeTimer: 0,
    ptySize: { cols: 0, rows: 0 },
  };
  // A key event carries one UTF-16 unit, so an emoji typed as Unicode keys
  // arrives in two halves. Half an emoji isn't valid text on its way to the
  // shell (it would be dropped): the first half waits for the second.
  let half = "";
  term.onData((data) => {
    data = half + data;
    half = "";
    const last = data.charCodeAt(data.length - 1);
    if (last >= 0xd800 && last <= 0xdbff) {
      half = data.slice(-1);
      data = data.slice(0, -1);
    }
    if (data) void api.ptyWrite(id, data);
  });
  term.onResize(({ cols, rows }) => schedulePtyResize(entry, cols, rows));
  term.onWriteParsed(() => {
    entry.dirty = true;
  });
  term.onSelectionChange(() => {
    if (useStore.getState().settings?.copyOnSelect && term.hasSelection()) void writeText(term.getSelection());
  });
  entries.set(id, entry);
  return entry;
}

function schedulePtyResize(e: Entry, cols: number, rows: number) {
  clearTimeout(e.resizeTimer);
  e.resizeTimer = window.setTimeout(() => {
    if (!e.started || (e.ptySize.cols === cols && e.ptySize.rows === rows)) return;
    e.ptySize = { cols, rows };
    void api.ptyResize(e.id, cols, rows);
  }, 60);
}

function enableWebgl(e: Entry) {
  // The DOM renderer draws text at its true weight over the frosted cell; GPU
  // rendering is opt-in for very busy terminals.
  if (!useStore.getState().settings?.gpuRendering) return;
  if (e.webgl || e.noWebgl || !e.opened) return;
  try {
    const gl = new WebglAddon();
    gl.onContextLoss(() => {
      gl.dispose();
      if (e.webgl === gl) e.webgl = null;
    });
    e.term.loadAddon(gl);
    e.webgl = gl;
  } catch {
    e.noWebgl = true;
  }
}

function disableWebgl(e: Entry) {
  if (!e.webgl) return;
  const gl = e.webgl;
  e.webgl = null;
  try {
    gl.dispose();
  } catch {
    /* already gone with its context */
  }
}

/** Shows terminal `id` inside `slot` (its cell), starting its shell the first time. */
export function attach(id: string, slot: HTMLElement) {
  const e = ensure(id);
  if (e.host.parentElement !== slot) slot.appendChild(e.host);
  if (!e.opened) {
    e.term.open(e.host);
    e.opened = true;
    // A programming font's ligatures (Cascadia Code's => as one arrow): xterm
    // draws each cell on its own unless told which runs go together. Loaded
    // before the GPU renderer, which takes the font features from it.
    e.term.loadAddon(new LigaturesAddon());
    e.term.textarea?.addEventListener("focus", () => useStore.getState().setFocused(id));
    keepImeBoxEmpty(e.host, e.term.textarea!);
  }
  enableWebgl(e);
  requestAnimationFrame(() => {
    fitNow(id);
    if (!e.started) void start(e);
    e.term.refresh(0, e.term.rows - 1);
    // The focused terminal (a new one, or the one you left on this screen)
    // gets the keyboard as soon as it's on screen.
    const st = useStore.getState();
    if (st.focused === id && !st.sheet && !st.settingsOpen && !st.folderRequest) e.term.focus();
  });
}

/** The emoji panel (Win + .) and other IMEs type into xterm's hidden
 *  textarea, and xterm works out what they typed by comparing the box before
 *  and after. Spaces, capitals and dead-key characters also land in the box
 *  (xterm sends them itself), and the panel replaces whatever is there: from
 *  "H C " to "🙃", xterm saw a shorter box and sent a Backspace instead of
 *  the emoji. The box is emptied before every key xterm looks at (outside a
 *  composition) and after every composition, so it only ever holds what's
 *  being picked. */
function keepImeBoxEmpty(host: HTMLElement, box: HTMLTextAreaElement) {
  let composing = false;
  // Capture on an ancestor: this runs before xterm's own keydown handler
  // takes its "before" copy of the box.
  host.addEventListener(
    "keydown",
    (e) => {
      if (!composing && !e.isComposing && e.target === box) box.value = "";
    },
    true,
  );
  box.addEventListener("compositionstart", () => {
    composing = true;
  });
  box.addEventListener("compositionend", () => {
    composing = false;
    // After xterm's own zero-delay read of the box.
    setTimeout(() => {
      if (!composing) box.value = "";
    }, 0);
  });
}

/** The cell went away (another screen, or the terminal is moving). */
export function detach(id: string) {
  const e = entries.get(id);
  if (e) disableWebgl(e);
}

export function fitNow(id: string) {
  const e = entries.get(id);
  if (!e || !e.opened || !e.host.isConnected) return;
  const dims = e.fit.proposeDimensions();
  if (!dims || !Number.isFinite(dims.cols) || !Number.isFinite(dims.rows)) return;
  const cols = Math.max(10, dims.cols);
  const rows = Math.max(2, dims.rows);
  if (cols !== e.term.cols || rows !== e.term.rows) e.term.resize(cols, rows);
}

/** `consent`: you asked for this shell just now (a Restart, "Start as
 *  administrator"), so an admin terminal may show the UAC prompt. */
async function start(e: Entry, consent = false) {
  e.started = true;
  const st = useStore.getState();
  const meta = st.ws.terms[e.id];
  if (!meta) return;
  const screen = st.screenOf(e.id);
  st.setRuntime(e.id, { status: "starting", error: undefined, exitCode: null, attention: null, startedAt: Date.now() });
  const channel = new Channel<ArrayBuffer | number[] | string>();
  channel.onmessage = (data) => {
    if (data instanceof ArrayBuffer) e.term.write(new Uint8Array(data));
    else if (Array.isArray(data)) e.term.write(Uint8Array.from(data));
    else if (typeof data === "string") e.term.write(data);
  };
  e.ptySize = { cols: e.term.cols, rows: e.term.rows };
  // A chat that was open here when Track closed is picked up again. A newly
  // opened terminal runs its screen's command, if it has one.
  const fresh = freshTerms.delete(e.id);
  const s = st.settings;
  const resume = s?.resumeChats ? meta.resume : null;
  const reopen = resume ? resumeLine(resume, s) : null;
  const startup = reopen ?? (fresh ? screen?.command?.trim() || null : null);
  try {
    const res = await api.ptySpawn(
      {
        id: e.id,
        shell: meta.shell,
        cwd: meta.cwd || screen?.cwd || null,
        cols: e.term.cols,
        rows: e.term.rows,
        startup,
        resume: reopen ? resume : null,
        admin: !!meta.admin,
        ask: fresh || consent,
        restore: !shown.has(e.id),
      },
      channel as Channel<ArrayBuffer>,
    );
    shown.add(e.id);
    useStore.getState().applyInfo(res.info);
    if (!meta.shell && res.info.shell) useStore.getState().updateTerm(e.id, { shell: res.info.shell });
  } catch (err) {
    e.started = false;
    if (String(err) === "admin-consent") useStore.getState().setRuntime(e.id, { status: "consent" });
    else useStore.getState().setRuntime(e.id, { status: "error", error: String(err) });
  }
}

/** Starts a fresh shell in a terminal whose process ended (or failed to start). */
export function restart(id: string) {
  const e = entries.get(id);
  if (!e) return;
  e.term.reset();
  e.started = false;
  void start(e, true);
  e.term.focus();
}

export function dispose(id: string) {
  const e = entries.get(id);
  if (!e) return;
  clearTimeout(e.resizeTimer);
  disableWebgl(e);
  e.term.dispose();
  e.host.remove();
  entries.delete(id);
  // Coming back (an archived screen restored) shows its saved output again.
  shown.delete(id);
}

// ---- saved output ------------------------------------------------------------------------

/** What terminal `id` shows (scrollback and screen, colors included), to be
 *  shown again when Track reopens it. Not while a full-screen program is up:
 *  the shell's own screen underneath is what comes back. Null when its shell
 *  hasn't run since Track opened, so whatever was saved before stays. */
export function serializeOutput(id: string): string | null {
  const e = entries.get(id);
  if (!e?.started) return null;
  e.dirty = false;
  return withoutBlankBottom(
    e.serialize.serialize({ scrollback: e.term.options.scrollback, excludeAltBuffer: true, excludeModes: true }),
  );
}

/** The serialized screen ends with its empty rows and a jump back up to the
 *  cursor. Shown in a shorter terminal, those rows would push the last lines
 *  out of view: only the rows down to the cursor are kept. */
export function withoutBlankBottom(s: string): string {
  const m = /((?:\r\n)+)(?:\x1b\[(\d+)A)?(?:\x1b\[\d+C)?$/.exec(s);
  if (!m) return s;
  const rows = m[1].length / 2;
  const up = Number(m[2] ?? 0);
  if (up > rows) return s;
  return s.slice(0, m.index) + "\r\n".repeat(rows - up);
}

/** Saves the output of the terminals that printed since (`all`: every one). */
async function saveOutputs(all: boolean) {
  if (!useStore.getState().settings?.restoreOutput) return;
  const saves: Promise<void>[] = [];
  for (const e of entries.values()) {
    if (!all && !e.dirty) continue;
    const data = serializeOutput(e.id);
    if (data) saves.push(api.ptySaveOutput(e.id, data).catch(() => {}));
  }
  await Promise.all(saves);
}

/** How often output is saved, for when Track doesn't get to quit (a crash, a reboot). */
const SAVE_EVERY_MS = 30_000;
window.setInterval(() => void saveOutputs(false), SAVE_EVERY_MS);
// Quitting or updating: Track waits for this before ending the shells.
void listen("save-output", async () => {
  await saveOutputs(true);
  await api.ptyOutputSaved();
});

export function focus(id: string) {
  const e = entries.get(id);
  if (e?.opened) e.term.focus();
}

export function blurAll() {
  for (const e of entries.values()) e.term.blur();
}

/** Applies font, cursor and theme changes to every terminal. */
export function applySettings() {
  const o = options(useStore.getState().settings);
  for (const e of entries.values()) {
    const t = e.term;
    if (t.options.fontFamily !== o.fontFamily) t.options.fontFamily = o.fontFamily;
    t.options.fontSize = sizeFor(e.id);
    t.options.lineHeight = o.lineHeight;
    t.options.cursorStyle = o.cursorStyle;
    t.options.cursorBlink = o.cursorBlink;
    t.options.scrollback = o.scrollback;
    t.options.theme = o.theme;
    if (useStore.getState().settings?.gpuRendering) {
      if (e.host.isConnected) enableWebgl(e);
    } else disableWebgl(e);
    fitNow(e.id);
  }
}

// ---- clipboard ---------------------------------------------------------------------------

/** The program in the terminal reads the mouse itself (Claude Code's
 *  fullscreen mode, vim, htop…): clicks are reported to it, not Track's. */
export function mouseTracking(id: string): boolean {
  const mode = entries.get(id)?.term.modes.mouseTrackingMode;
  return !!mode && mode !== "none";
}

export function hasSelection(id: string): boolean {
  return !!entries.get(id)?.term.hasSelection();
}

export async function copySelection(id: string): Promise<boolean> {
  const t = entries.get(id)?.term;
  if (!t?.hasSelection()) return false;
  await writeText(t.getSelection());
  t.clearSelection();
  return true;
}

export async function paste(id: string) {
  const t = entries.get(id)?.term;
  if (!t) return;
  const text = await readText().catch(() => "");
  if (text) t.paste(text);
  t.focus();
}

/** Types text as if pasted (bracketed when the program asked for it). */
export function pasteText(id: string, text: string) {
  const t = entries.get(id)?.term;
  if (!t) return;
  t.paste(text);
  t.focus();
}

export function selectAll(id: string) {
  entries.get(id)?.term.selectAll();
}

export function clear(id: string) {
  entries.get(id)?.term.clear();
}

// ---- search ----------------------------------------------------------------------------

export function searchAddon(id: string): SearchAddon | undefined {
  return entries.get(id)?.search;
}

/** Gives one terminal its own text size (null goes back to Settings). */
export function setTermFontSize(id: string, size: number | null) {
  useStore.getState().updateTerm(id, { fontSize: size });
  const e = entries.get(id);
  if (!e) return;
  e.term.options.fontSize = sizeFor(id);
  fitNow(id);
}

export function termFontSize(id: string): number {
  return sizeFor(id);
}
