/* oxlint-disable react-perf/jsx-no-jsx-as-prop, react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import {
  type AgentRef,
  type PluginPopoverProps,
  type PluginSidebarItemProps,
  type PluginSidebarViewProps,
  type PluginWorkspaceRowBadgeItemProps,
  type ProjectRef,
  type TerminalRef,
  type WorkspaceRef,
  useAgent,
  useProject,
  useProjects,
  useSettings,
  useTerminal,
  useTerminals,
  useWorkspace,
  useWorkspaces,
} from "@getpaseo/plugin/client";
import {
  ScrollView,
  Shortcut,
  SidebarFooterIcon,
  SidebarRow,
  SidebarSeparator,
  WorkspaceRowBadge,
} from "@getpaseo/plugin/client/ui";
import { Pressable, Text, View } from "react-native";
import { preferences } from "../shared/contracts";
import { diamond } from "./icons";
import { PlainButton, useLook } from "./look";

function Popover({ theme, close, openScreen }: PluginPopoverProps) {
  const look = useLook(theme);
  return (
    <View style={{ padding: 12, gap: 8 }} testID="everywhere-popover">
      <Text style={look.text}>A popover</Text>
      <PlainButton
        title="Open the kit"
        theme={theme}
        onPress={() => {
          close();
          openScreen({ screenId: "kit" });
        }}
      />
    </View>
  );
}

export function HeaderItem({
  theme,
  currentScreen,
  openScreen,
  openPopover,
}: PluginSidebarItemProps) {
  return (
    <>
      <SidebarRow
        id="kit"
        icon="Blocks"
        label="Kit"
        active={currentScreen?.screenId === "kit"}
        onPress={() => openScreen({ screenId: "kit" })}
        trailing={<Shortcut action="open" />}
      />
      <SidebarRow
        id="state"
        icon={{ svg: diamond }}
        label="State"
        active={currentScreen?.screenId === "state"}
        onPress={() => openScreen({ screenId: "state", params: { from: "sidebar" } })}
        trailing={
          <Pressable
            accessibilityLabel="More"
            hitSlop={6}
            testID="everywhere-row-more"
            onPress={() => openPopover(Popover)}
          >
            <Text style={{ color: theme.colors.foregroundMuted }}>…</Text>
          </Pressable>
        }
      />
      <SidebarSeparator />
      <SidebarRow
        id="popover"
        icon="Compass"
        label="Popover"
        onPress={() => openPopover(Popover)}
      />
    </>
  );
}

export function FooterRow({ openPopover }: PluginSidebarItemProps) {
  return <SidebarRow icon="LifeBuoy" onPress={() => openPopover(Popover)} />;
}

export function FooterIcon({ currentScreen, openScreen }: PluginSidebarItemProps) {
  return (
    <SidebarFooterIcon
      icon="Inbox"
      active={currentScreen?.screenId === "details"}
      badge={{ text: "3", tone: "warning", accessibilityLabel: "3 waiting" }}
      onPress={() => openScreen({ screenId: "details", params: { from: "footer" } })}
    />
  );
}

export function RowBadge({ workspaceId }: PluginWorkspaceRowBadgeItemProps) {
  const settings = useSettings(preferences);
  if (settings.status === "ready" && !settings.values.badges) return null;
  return <WorkspaceRowBadge icon="GitMerge" label={`#${workspaceId.length}`} tone="info" />;
}

export function SidebarView(view: PluginSidebarViewProps) {
  const look = useLook(view.theme);
  const projects = useProjects();
  const workspaces = useWorkspaces();
  const terminals = useTerminals();
  return (
    <ScrollView testID="everywhere-view" contentContainerStyle={{ padding: 12, gap: 8 }}>
      <Text style={look.heading}>Projects</Text>
      {projects.map((project) => (
        <ProjectRow key={project.key} project={project} view={view} />
      ))}
      <Text style={look.heading}>Workspaces</Text>
      {workspaces.map((reference) => (
        <PlainButton
          key={reference.key}
          title={reference.id}
          theme={view.theme}
          onPress={() => view.navigation.openWorkspace(reference)}
        />
      ))}
      <Text style={look.heading}>Terminals</Text>
      {terminals.map((terminal) => (
        <TerminalRow key={terminal.key} terminal={terminal} view={view} />
      ))}
      {view.active.workspace ? (
        <ActiveWorkspace workspace={view.active.workspace} agent={view.active.agent} view={view} />
      ) : null}
    </ScrollView>
  );
}

function ActiveWorkspace({
  workspace,
  agent,
  view,
}: {
  workspace: WorkspaceRef;
  agent: AgentRef | null;
  view: PluginSidebarViewProps;
}) {
  const look = useLook(view.theme);
  const snapshot = useWorkspace(workspace);
  return (
    <>
      <Text style={look.muted}>Open: {snapshot?.name ?? "none"}</Text>
      {agent ? <ActiveAgent agent={agent} view={view} /> : null}
    </>
  );
}

function ActiveAgent({ agent, view }: { agent: AgentRef; view: PluginSidebarViewProps }) {
  const look = useLook(view.theme);
  const snapshot = useAgent(agent);
  return <Text style={look.muted}>Agent: {snapshot?.title ?? "none"}</Text>;
}

function ProjectRow({ project, view }: { project: ProjectRef; view: PluginSidebarViewProps }) {
  const snapshot = useProject(project);
  if (!snapshot) return null;
  return (
    <PlainButton
      title={snapshot.displayName}
      theme={view.theme}
      onPress={() => view.navigation.openProject(project)}
    />
  );
}

function TerminalRow({ terminal, view }: { terminal: TerminalRef; view: PluginSidebarViewProps }) {
  const snapshot = useTerminal(terminal);
  if (!snapshot) return null;
  return (
    <PlainButton
      title={snapshot.title}
      theme={view.theme}
      onPress={() => view.navigation.openTerminal(terminal)}
    />
  );
}
