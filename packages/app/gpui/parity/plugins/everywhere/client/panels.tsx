/* oxlint-disable react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import {
  type PluginAgentPanelProps,
  PluginFileConflictError,
  PluginFileDeletedError,
  type PluginFilePanelProps,
  type PluginScreenProps,
  type PluginWorkspacePanelProps,
  useActionHandler,
  useActionScope,
  useFileBytes,
  useFileText,
  useFileUrl,
  useTabState,
  useWorkspaceLayout,
} from "@getpaseo/plugin/client";
import {
  AgentChat,
  DocumentFrame,
  HtmlFrame,
  type HtmlFrameHandle,
  Loading,
  ScrollView,
  TextInput,
} from "@getpaseo/plugin/client/ui";
import { useRef, useState } from "react";
import { Image, Text, View } from "react-native";
import { z } from "zod";
import { PlainButton, useLook } from "./look";
import { PAGE } from "./page";

export const boardParams = z.object({ topic: z.string().optional() });
const boardState = z.object({ presses: z.number() });

/** A workspace panel: tab state, the workspace's layout, an action scope and the browser. */
export function Board({
  theme,
  workspaceId,
  params,
  revision,
  tab,
  navigation,
}: PluginWorkspacePanelProps<z.output<typeof boardParams>>) {
  const look = useLook(theme);
  const [{ presses }, setState] = useTabState(tab, boardState, { presses: 0 });
  const layout = useWorkspaceLayout(workspaceId);
  const summary = useWorkspaceLayout(workspaceId, ({ panes, tabs, explorer }) =>
    JSON.stringify({ panes: panes.length, tabs: tabs.length, explorer: explorer.visible }),
  );
  const scope = useActionScope("board");
  useActionHandler("press", () => setState({ presses: presses + 1 }), { scope });
  return (
    <View style={look.screen} testID="everywhere-board">
      <Text testID="everywhere-board-state" style={look.text}>
        {JSON.stringify({ presses, topic: params.topic, revision })} {summary}
      </Text>
      <View style={look.row}>
        <PlainButton
          testID="everywhere-board-press"
          title="Press"
          theme={theme}
          onPress={() => setState({ presses: presses + 1 })}
        />
        <PlainButton
          title="Beside"
          testID="everywhere-board-beside"
          theme={theme}
          onPress={() =>
            layout.open(
              { panelId: "board", params: { topic: "beside" } },
              { placement: { type: "beside" } },
            )
          }
        />
        <PlainButton
          title="Explorer"
          testID="everywhere-board-explorer"
          theme={theme}
          onPress={() =>
            layout.open(
              { panelId: "board", params: { topic: "explorer" } },
              { placement: { type: "explorer" } },
            )
          }
        />
        <PlainButton title="Rename" theme={theme} onPress={() => tab.setTitle("Renamed")} />
        <PlainButton title="Unsaved" theme={theme} onPress={() => tab.setModified(true)} />
        {navigation?.openBrowser ? (
          <PlainButton
            title="Browser"
            testID="everywhere-board-browser"
            theme={theme}
            onPress={() => navigation.openBrowser?.({ url: "https://example.com/", workspaceId })}
          />
        ) : null}
      </View>
    </View>
  );
}

export function Conversation({ params }: PluginAgentPanelProps) {
  return (
    <AgentChat
      agentId={params.agentId}
      composer={{ controls: "none", placeholder: "Write to the agent" }}
      testID="everywhere-conversation"
    />
  );
}

export function NoteEditor({ file, theme, tab }: PluginFilePanelProps) {
  const look = useLook(theme);
  const text = useFileText(file);
  const [draft, setDraft] = useState<string | null>(null);
  const [message, setMessage] = useState("");
  if (text.status === "loading") return <Loading />;
  if (text.status === "error") {
    return (
      <Text style={look.text}>
        {text.error instanceof PluginFileDeletedError ? "The file is gone" : text.error.message}
      </Text>
    );
  }
  const save = async () => {
    try {
      await file.writeText(draft ?? text.text);
      tab.setModified(false);
      setMessage("Saved");
    } catch (error) {
      setMessage(error instanceof PluginFileConflictError ? "Changed on disk" : String(error));
    }
  };
  return (
    <View style={look.screen}>
      <TextInput
        testID="everywhere-note"
        multiline
        style={{ flex: 1, color: theme.colors.foreground }}
        value={draft ?? text.text}
        onChangeText={(next) => {
          setDraft(next);
          tab.setModified(next !== text.text);
        }}
      />
      <PlainButton
        testID="everywhere-note-save"
        title="Save"
        theme={theme}
        onPress={() => void save()}
      />
      <Text style={look.muted}>
        {file.name}, {file.size} bytes. {message}
      </Text>
    </View>
  );
}

export function PictureViewer({ file, theme }: PluginFilePanelProps) {
  const look = useLook(theme);
  const url = useFileUrl(file);
  const bytes = useFileBytes(file);
  return (
    <View style={look.screen}>
      {url.status === "ready" ? (
        <Image source={{ uri: url.url }} style={{ width: 160, height: 100 }} />
      ) : null}
      <Text testID="everywhere-picture" style={look.muted}>
        {bytes.status === "ready" ? `${bytes.bytes.byteLength} bytes` : bytes.status}
      </Text>
    </View>
  );
}

export function DocumentViewer({ file }: PluginFilePanelProps) {
  const url = useFileUrl(file);
  if (url.status !== "ready") return <Loading />;
  return <DocumentFrame url={url.url} testID="everywhere-document" />;
}

/** A page in a frame: its messages, errors, size and policy. */
export function Frame({ theme }: PluginScreenProps) {
  const look = useLook(theme);
  const frame = useRef<HtmlFrameHandle>(null);
  const [active, setActive] = useState(true);
  const [height, setHeight] = useState(0);
  const [log, setLog] = useState<string[]>([]);
  const add = (line: string) => setLog((lines) => [...lines, line]);
  return (
    <ScrollView testID="everywhere-frames" contentContainerStyle={{ padding: 24, gap: 12 }}>
      <View style={look.row}>
        <PlainButton
          testID="everywhere-frame-grow"
          title="Add a line"
          theme={theme}
          onPress={() => frame.current?.postMessage({ type: "grow" })}
        />
        {["leave", "reload", "echo", "odd"].map((type) => (
          <PlainButton
            key={type}
            testID={`everywhere-frame-${type}`}
            title={type}
            theme={theme}
            onPress={() =>
              frame.current?.postMessage({ type, text: '"\\\u2028</script>', ["__proto__"]: 1 })
            }
          />
        ))}
        <PlainButton
          testID="everywhere-frame-active"
          title={active ? "Pause" : "Resume"}
          theme={theme}
          onPress={() => setActive(!active)}
        />
      </View>
      <HtmlFrame
        ref={frame}
        testID="everywhere-frame"
        html={PAGE}
        active={active}
        csp={{ resourceDomains: ["http://example.com"] }}
        onContentHeight={(event) => setHeight(event.height)}
        onLoad={() => add("load")}
        onMessage={(message) => add(`message ${JSON.stringify(message)}`)}
        onError={(event) => add(`${event.type}: ${event.message}`)}
      />
      <Text testID="everywhere-frame-log" style={look.muted}>
        {`height ${height}\n${log.join("\n")}`}
      </Text>
    </ScrollView>
  );
}
