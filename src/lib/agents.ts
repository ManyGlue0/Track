import type { AgentSession, AgentTool, Settings } from "./api";

/** How each AI CLI picks a chat up again: `exact` resumes the chat a hook
 *  reported ({id}); `latest` continues the newest chat in the terminal's
 *  folder, for chats Track only knows the CLI of. */
export const AGENTS: Record<AgentTool, { name: string; exact: string | null; latest: string }> = {
  claude: { name: "Claude Code", exact: "claude --resume {id}", latest: "claude --continue" },
  codex: { name: "Codex", exact: "codex resume {id}", latest: "codex resume --last" },
  droid: { name: "Droid", exact: "droid -r {id}", latest: "droid -r" },
  gemini: { name: "Gemini CLI", exact: "gemini -r {id}", latest: "gemini -r latest" },
  opencode: { name: "OpenCode", exact: "opencode -s {id}", latest: "opencode -c" },
  pi: { name: "Pi", exact: null, latest: "pi -c" },
  antigravity: { name: "Antigravity CLI", exact: "agy --conversation {id}", latest: "agy -c" },
};

/** The line that reopens `session` in a fresh shell. Claude Code's and Codex's
 *  exact commands can be changed in Settings. */
export function resumeLine(session: AgentSession, settings: Settings | null): string | null {
  const agent = AGENTS[session.tool];
  if (!agent) return null;
  if (!session.id) return agent.latest;
  const custom = session.tool === "claude" ? settings?.claudeResume : session.tool === "codex" ? settings?.codexResume : null;
  const template = custom?.includes("{id}") ? custom : agent.exact;
  return template ? template.replaceAll("{id}", session.id) : agent.latest;
}
