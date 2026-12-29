import { Platform } from "react-native";
import type { StreamItem } from "@/types/stream";

/** Accept a document only from a widget payload, never from a tool's arbitrary text output. */
function widgetCode(value: unknown): string | null {
  if (typeof value === "string" && value.trimStart().startsWith("{")) {
    try {
      value = JSON.parse(value);
    } catch {
      return null;
    }
  }
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const data = value as Record<string, unknown>;
  const code = data.widget_code ?? data.widgetCode ?? data.html ?? data.svg;
  return typeof code === "string" && code.trimStart().startsWith("<") ? code : null;
}

function readWidget(item: StreamItem): string | null {
  if (item.kind === "plugin") {
    // A projected card retains its source. Other plugins own their own UI, even for this tool.
    if (!/(?:^|\/)codex-style(?:-visualize)?$/i.test(item.pluginId)) return null;
    if (item.itemKind !== "visualize" && item.itemKind !== "visualize-widget") return null;
    if (item.source?.kind === "tool_call") {
      if (item.source.payload.data.status !== "completed") return null;
      return widgetCode(item.data) ?? readWidget(item.source);
    }
    return widgetCode(item.data);
  }
  if (item.kind !== "tool_call" || item.payload.source !== "agent") return null;
  const { provider, name, mcp, status, detail } = item.payload.data;
  if (provider !== "codex" || status !== "completed" || detail.type !== "unknown") return null;
  // Prefer the structured identity. A tool of another server can have the same display name.
  const matches = mcp
    ? mcp.server === "visualize" && mcp.tool === "show_widget"
    : name === "visualize.show_widget" ||
      name === "mcp__visualize__show_widget" ||
      name === "visualize";
  return matches ? (widgetCode(detail.input) ?? widgetCode(detail.output)) : null;
}

/** The same decision for grouping, completed turns and the row itself. */
export function codexVisualize(item: StreamItem): string | null {
  return Platform.OS === "macos" ? readWidget(item) : null;
}
