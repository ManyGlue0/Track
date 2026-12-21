import { Check } from "lucide-react";
import { AGENTS } from "../lib/agents";
import type { AgentTool } from "../lib/api";
import { Button } from "./ui";

const LOGOS = import.meta.glob<string>("../assets/agents/*.svg", { query: "?raw", import: "default", eager: true });
const logo = (tool: AgentTool) => LOGOS[`../assets/agents/${tool}.svg`] ?? "";

/** Where Track's hook stands in a CLI: "missing" (not set up here yet), "off",
 *  "on", "outdated" (installed for another copy of Track) or "error". */
export interface HookState {
  state: "missing" | "off" | "on" | "outdated" | "error";
  message: string | null;
}

/**
 * One AI CLI: its logo, its name, and what Track does with it. A CLI with a
 * hook installs it here; one without reopens its latest chat by itself.
 */
export function AgentCard({
  tool,
  hook,
  busy,
  onInstall,
  onRemove,
}: {
  tool: AgentTool;
  /** Undefined for a CLI without a hook; null while its state loads. */
  hook?: HookState | null;
  busy: boolean;
  onInstall: () => void;
  onRemove: () => void;
}) {
  const name = AGENTS[tool].name;
  let action: React.ReactNode;
  if (hook === undefined) {
    action = <span className="agent-ready">Ready</span>;
  } else if (hook === null) {
    action = null;
  } else if (hook.state === "on") {
    action = (
      <button className="agent-installed" disabled={busy} onClick={onRemove} aria-label={`Remove Track's hook from ${name}`}>
        <span className="agent-installed-label">
          <Check size={12} strokeWidth={2.6} /> Installed
        </span>
        <span className="agent-remove-label">Remove</span>
      </button>
    );
  } else {
    action = (
      <Button variant="default" className="agent-install" disabled={busy || hook.state === "error"} title={hook.message ?? undefined} onClick={onInstall}>
        {hook.state === "outdated" ? "Update" : "Install"}
      </Button>
    );
  }
  return (
    <div className="agent-card">
      <div className="agent-logo" dangerouslySetInnerHTML={{ __html: logo(tool) }} />
      <div className="agent-name" title={name}>
        {name}
      </div>
      <div className="agent-action">{action}</div>
    </div>
  );
}
