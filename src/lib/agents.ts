import type { AgentSession, AgentTool, HookAgent } from "./api";

export interface Agent {
  name: string;
  /** Resumes the chat a hook reported ({id}); null when none ever reports one. */
  exact: string | null;
  /** Continues the newest chat in the terminal's folder, for chats Track only knows the CLI of. */
  latest: string;
  /** How Track learns which chat is open: a hook it installs ("codex" has its own kind). */
  hook?: HookAgent | "codex";
  /** Flags that pick, start or prompt a chat: a resumed chat leaves them out (and the value after them). */
  drop: string[];
}

/** How each AI CLI picks a chat up again. */
export const AGENTS: Record<AgentTool, Agent> = {
  claude: {
    name: "Claude Code",
    exact: "claude --resume {id}",
    latest: "claude --continue",
    hook: "claude",
    drop: ["-c", "--continue", "-r", "--resume", "--session-id", "-p", "--print", "--fork-session", "--from-pr", "-n", "--name", "--cloud", "--desktop", "--bg", "--background"],
  },
  codex: { name: "Codex", exact: "codex resume {id}", latest: "codex resume --last", hook: "codex", drop: ["--last", "--all"] },
  droid: { name: "Droid", exact: "droid -r {id}", latest: "droid -r", hook: "droid", drop: ["-r", "--resume"] },
  grok: { name: "Grok Build", exact: "grok --resume {id}", latest: "grok -c", hook: "grok", drop: ["-c", "--continue", "-r", "--resume", "-s", "--session-id", "-p", "--prompt"] },
  copilot: {
    name: "Copilot CLI",
    exact: "copilot --resume={id}",
    latest: "copilot --continue",
    hook: "copilot",
    drop: ["--continue", "-r", "--resume", "--session-id", "-p", "--prompt", "-i", "--interactive"],
  },
  opencode: { name: "OpenCode", exact: "opencode -s {id}", latest: "opencode -c", drop: ["-c", "--continue", "-s", "--session", "--prompt"] },
  pi: { name: "Pi", exact: null, latest: "pi -c", drop: ["-c", "--continue", "-r", "--resume", "--session", "-p", "--print"] },
  omp: { name: "Oh My Pi", exact: "omp --resume {id}", latest: "omp -c", drop: ["-c", "--continue", "-r", "--resume", "--session", "-p", "--print"] },
  antigravity: { name: "Antigravity CLI", exact: "agy --conversation {id}", latest: "agy -c", drop: ["-c", "--continue", "--conversation"] },
  qwen: { name: "Qwen Code", exact: "qwen --resume {id}", latest: "qwen --continue", drop: ["-c", "--continue", "-r", "--resume", "-p", "--prompt", "-i", "--prompt-interactive"] },
  kimi: { name: "Kimi Code", exact: "kimi --session {id}", latest: "kimi --continue", drop: ["-c", "--continue", "-S", "--session", "-r", "--resume", "-p", "--prompt"] },
  kilo: { name: "Kilo Code", exact: "kilo -s {id}", latest: "kilo -c", drop: ["-c", "--continue", "-s", "--session", "--fork", "--prompt"] },
  vibe: { name: "Mistral Vibe", exact: "vibe --resume {id}", latest: "vibe --continue", drop: ["-c", "--continue", "--resume", "-p", "--prompt"] },
  gemini: { name: "Gemini CLI", exact: "gemini -r {id}", latest: "gemini -r latest", drop: ["-r", "--resume", "-p", "--prompt", "-i", "--prompt-interactive"] },
};

/** The line that reopens `session` in a fresh shell, with the flags the CLI was started with. */
export function resumeLine(session: AgentSession): string | null {
  const agent = AGENTS[session.tool];
  if (!agent) return null;
  const base = session.id && agent.exact ? agent.exact.replaceAll("{id}", session.id) : agent.latest;
  const flags = keptFlags(session.args ?? [], agent.drop);
  return flags.length ? `${base} ${flags.join(" ")}` : base;
}

/** Characters every shell Track runs (pwsh, cmd, Git Bash) reads literally inside double quotes. */
const SAFE = /^[^"$`%!^\r\n]*$/;
const PLAIN = /^[A-Za-z0-9_\-.:/\\=@,+~]+$/;

/**
 * The flags in `args` that still fit a resumed chat, quoted for a shell.
 * Words before the first flag are a subcommand or a prompt: they go. A word
 * right after a flag is that flag's value. A word with spaces right after a
 * flag could be its value or a prompt: both go, since typing a prompt again
 * would make the agent act on it.
 */
export function keptFlags(args: string[], drop: string[]): string[] {
  const groups: string[][] = [];
  const unsure = new Set<string[]>();
  for (const arg of args) {
    const last = groups[groups.length - 1];
    if (arg.startsWith("-") && arg !== "-" && arg !== "--") groups.push([arg]);
    else if (!last || last[0].includes("=")) continue;
    else if (!/\s/.test(arg)) last.push(arg);
    else if (last.length === 1) unsure.add(last);
  }
  return groups
    .filter((g) => !unsure.has(g))
    .filter(([flag]) => !drop.includes(flag.split("=")[0]))
    .filter((g) => g.every((a) => SAFE.test(a)))
    .flatMap((g) => g.map((a) => (PLAIN.test(a) ? a : `"${a}"`)));
}
