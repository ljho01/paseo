import type { PluginClientContext } from "@getpaseo/plugin/client";
import {
  Card,
  cardData,
  ChatFooter,
  ComposerControls,
  NewWorkspaceControls,
  PillItem,
  PopoverContent,
  Thought,
  thoughtData,
} from "./client/chat";
import { Broken, Details } from "./client/details";
import { createKit } from "./client/kit";
import {
  Board,
  boardParams,
  Conversation,
  DocumentViewer,
  Frame,
  NoteEditor,
  PictureViewer,
} from "./client/panels";
import { Preferences } from "./client/settings";
import { FooterIcon, FooterRow, HeaderItem, RowBadge, SidebarView } from "./client/sidebar";
import { messages, State } from "./client/state";
import { notes, ticks } from "./shared/contracts";

export default function contribute(client: PluginClientContext) {
  client.addScreen({ id: "kit", title: "Kit", Component: createKit(client.playAudio) });
  client.addScreen({ id: "state", title: messages.message("title"), Component: State });
  client.addScreen({ id: "frame", title: "Frame", Component: Frame });
  client.addScreen({
    id: "details",
    title: (params) => `Details from ${params.from ?? "nowhere"}`,
    Component: Details,
  });
  client.addScreen({ id: "broken", title: "Broken", Component: Broken });
  client.addSettingsScreen({
    id: "display",
    title: "Display",
    icon: "Palette",
    Component: Preferences,
  });

  client.addSidebarHeaderItem({ id: "rows", title: "Rows", Component: HeaderItem });
  client.addSidebarFooterItem({ id: "support", title: "Support", Component: FooterRow });
  client.addSidebarFooterIcon({ id: "inbox", title: "Inbox", Component: FooterIcon });
  client.addSidebarView({ id: "all", title: "Everything", Component: SidebarView });
  client.addWorkspaceRowBadgeItem({
    id: "length",
    title: "Length",
    icon: "Ruler",
    Component: RowBadge,
  });

  client.addWorkspacePanel({
    id: "board",
    title: "Board",
    icon: "Kanban",
    locations: ["workspace", "explorer"],
    params: boardParams,
    identity: ({ topic }) => topic ?? "",
    Component: Board,
  });
  client.addAgentPanel({
    id: "conversation",
    title: "Conversation",
    icon: "MessagesSquare",
    Component: Conversation,
  });
  client.addFilePanel({
    id: "note",
    title: "Note",
    icon: "NotebookPen",
    files: { extensions: ["note"] },
    Component: NoteEditor,
  });
  client.addFilePanel({
    id: "picture",
    title: "Picture",
    icon: "Image",
    files: { extensions: ["png"] },
    Component: PictureViewer,
  });
  client.addFilePanel({
    id: "document",
    title: "Document",
    icon: "FileText",
    files: { extensions: ["pdf"] },
    Component: DocumentViewer,
  });

  client.addComposerItem({ id: "controls", Component: ComposerControls });
  client.addComposerPillItem({ id: "usage", title: "Usage", Component: PillItem });
  client.addChatFooterItem({ id: "footer", Component: ChatFooter });
  client.addNewWorkspaceItem({ id: "issue", Component: NewWorkspaceControls });
  client.addAttachmentSource(notes);
  client.addTimelineRenderer({ kind: "card", version: 1, schema: cardData, Component: Card });
  client.addTimelineRenderer({
    kind: "thought",
    version: 1,
    schema: thoughtData,
    Component: Thought,
  });
  client.addTimelineTransformer({
    id: "thought",
    query: { itemType: "reasoning" },
    transform: ({ item, phase }) => ({
      items: [
        {
          type: "plugin",
          id: "text",
          kind: "thought",
          version: 1,
          data: { text: item.text, phase },
        },
      ],
    }),
  });
  client.addTheme({
    id: "plum",
    name: "Plum",
    appearance: "dark",
    colors: {
      background: "#1f1326",
      foreground: "#f5e9ff",
      raised: "#2d1c38",
      control: "#3b2649",
      border: "#4a305c",
      accent: "#d9a6ff",
      mutedForeground: "#b79ac9",
      ring: "#8b5fa8",
    },
  });

  client.addAction({
    id: "open",
    title: "Open the kit",
    icon: "Blocks",
    context: "global",
    run: ({ openScreen }) => openScreen({ screenId: "kit" }),
  });
  client.addAction({ id: "press", title: "Press on the board", context: "workspace" });
  client.addKeybinding({ action: "open", combo: "Mod+Shift+Y" });
  client.addKeybinding({ action: "press", combo: "J", when: { scope: "board" } });
  client.addCommandCenterItem({ id: "open-kit", action: "open", keywords: ["fixture"] });
  client.addCommandCenterItem({
    id: "open-frame",
    title: "Open the frame",
    icon: "AppWindow",
    context: "global",
    onSelect: ({ openScreen }) => openScreen({ screenId: "frame" }),
  });
  client.addCommandCenterItem({
    id: "open-broken",
    title: "Open the broken screen",
    icon: "Bug",
    context: "global",
    onSelect: ({ openScreen }) => openScreen({ screenId: "broken" }),
  });
  client.addCommandCenterItem({
    id: "open-board",
    title: "Open the board",
    icon: "Kanban",
    context: "workspace",
    onSelect: ({ workspaceLayout }) => void workspaceLayout.open({ panelId: "board" }),
  });
  client.addCommandCenterItem({
    id: "open-conversation",
    title: "Open the conversation",
    icon: "MessagesSquare",
    context: "agent",
    onSelect: ({ workspaceLayout, agent }) =>
      void workspaceLayout.open({ panelId: "conversation", params: { agentId: agent.id } }),
  });
  client.addSlashCommand({
    name: "board",
    description: "Open the board",
    argumentHint: "topic",
    context: "workspace",
    onSubmit: ({ workspaceLayout, args }) =>
      void workspaceLayout.open({ panelId: "board", params: { topic: args } }),
  });

  addButtons(client);
  client.onNotificationOpen(({ openScreen, event }) =>
    openScreen({ screenId: "details", params: { from: String(event.data?.from) } }),
  );
  client.subscribe(ticks, { count: 1 }, () => {});
  return () => {};
}

/** Header buttons and pills belong to a workspace or an agent, so they follow the daemon's lists. */
function addButtons({ paseo, addHeaderButton, addComposerPill, openScreen }: PluginClientContext) {
  void (async () => {
    for (const { id } of (await paseo.workspaces.list()).entries) {
      addHeaderButton({
        id: "popover",
        workspaceId: id,
        button: {
          title: "A popover",
          icon: "PanelTop",
          label: "Popover",
          behavior: { kind: "popover", Content: PopoverContent },
        },
      });
      addHeaderButton({
        id: "menu",
        workspaceId: id,
        button: {
          title: "A menu",
          icon: "Ellipsis",
          behavior: {
            kind: "menu",
            items: [
              {
                kind: "item",
                id: "kit",
                title: "Open the kit",
                icon: "Blocks",
                behavior: { kind: "action", onPress: () => openScreen({ screenId: "kit" }) },
              },
              { kind: "separator", id: "line" },
              {
                kind: "item",
                id: "more",
                title: "More",
                behavior: { kind: "popover", Content: PopoverContent },
              },
              {
                kind: "item",
                id: "off",
                title: "Not now",
                disabled: true,
                behavior: { kind: "action", onPress: () => {} },
              },
            ],
          },
        },
      });
    }
    for (const { agent } of (await paseo.agents.list()).entries) {
      const { id, workspaceId } = agent;
      if (!workspaceId) continue;
      const pill = addComposerPill({
        id: "review",
        workspaceId,
        agentId: id,
        button: {
          title: "Reviews",
          icon: "GitPullRequest",
          label: "Review",
          behavior: {
            kind: "action",
            onPress: () => pill.update({ label: "Reviewed", icon: "Check" }),
          },
        },
      });
    }
  })();
}
