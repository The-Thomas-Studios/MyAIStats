// Display names and colours of data sources. Colours follow the entity, never its rank: the
// eight most common tools own the eight validated categorical slots (in slot order, so
// stacked charts keep adjacent slots apart); the rest share a neutral.

export interface ToolMeta {
  name: string;
  /** CSS variable of the series colour. */
  color: string;
  /** Sort order in stacks and legends. */
  order: number;
}

const T = (name: string, slot: number | null, order: number): ToolMeta => ({
  name,
  color: slot ? `var(--s${slot})` : "var(--s-other)",
  order,
});

export const TOOLS: Record<string, ToolMeta> = {
  codex: T("Codex", 1, 1),
  claude_code: T("Claude Code", 2, 2),
  gemini: T("Gemini CLI", 3, 3),
  antigravity: T("Antigravity", 4, 4),
  copilot: T("GitHub Copilot", 5, 5),
  opencode: T("OpenCode", 6, 6),
  cursor: T("Cursor", 7, 7),
  cline: T("Cline", 8, 8),
  roo_code: T("Roo Code", null, 20),
  kilo_code: T("Kilo Code", null, 21),
  kilo_cli: T("Kilo CLI", null, 22),
  cline_cli: T("Cline CLI", null, 23),
  qwen: T("Qwen Code", null, 24),
  droid: T("Factory Droid", null, 25),
  goose: T("Goose", null, 26),
  kimi: T("Kimi CLI", null, 27),
  grok: T("Grok CLI", null, 28),
  zed: T("Zed", null, 29),
  amp: T("Amp", null, 30),
  ollama: T("Ollama", null, 31),
  lmstudio: T("LM Studio", null, 32),
};

export function toolMeta(id: string): ToolMeta {
  const m = TOOLS[id];
  if (m) return m;
  if (id.startsWith("custom:")) return T(id.slice(7), null, 40);
  if (id.startsWith("plugin:")) return T(id.slice(7), null, 45);
  return T(id, null, 50);
}

export const toolName = (id: string) => toolMeta(id).name;
export const toolColor = (id: string) => toolMeta(id).color;
export const TOOL_IDS = Object.keys(TOOLS);

/** Machine name of rows imported from ccusage or Tokscale files (`core::interop::MACHINE`). */
export const IMPORT_MACHINE = "@import";

/** Display name of a machine: this computer, imported files, or the name itself. */
/** Machine name of Claude Code sessions that ran in Anthropic's cloud. */
export const CLOUD_MACHINE = "cloud";

export function machineLabel(id: string, t: (k: string) => string): string {
  if (!id) return t("filters.thisComputer");
  if (id === IMPORT_MACHINE) return t("interop.machine");
  if (id === CLOUD_MACHINE) return t("cloud.machine");
  return id;
}
