/* oxlint-disable react-perf/jsx-no-new-array-as-prop, react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import {
  type PluginButtonContentProps,
  type PluginChatFooterItemProps,
  type PluginComposerItemProps,
  type PluginComposerPillItemProps,
  type PluginComposerPillPopoverProps,
  type PluginNewWorkspaceItemProps,
  type PluginTimelineItemProps,
  useComposer,
  useComposers,
  useNewWorkspace,
} from "@getpaseo/plugin/client";
import {
  Action,
  Combobox,
  ComposerPill,
  Icon,
  Select,
  StreamedText,
  TextInput,
  Toggle,
  useToast,
} from "@getpaseo/plugin/client/ui";
import { useState } from "react";
import { Text, View } from "react-native";
import { z } from "zod";
import { useLook } from "./look";

export const cardData = z.object({ label: z.string(), phase: z.enum(["streaming", "complete"]) });
export const thoughtData = z.object({ text: z.string(), phase: z.enum(["streaming", "complete"]) });

export function Card({
  item,
  theme,
  timestamp,
}: PluginTimelineItemProps<z.output<typeof cardData>>) {
  const look = useLook(theme);
  return (
    <View style={look.card} testID="everywhere-card">
      <View style={look.row}>
        <Icon name="Sparkles" size={14} color={theme.colors.accent} />
        <Text style={look.text}>{item.data.label}</Text>
      </View>
      <Text style={look.muted}>{timestamp instanceof Date ? "A plugin's timeline card" : "?"}</Text>
    </View>
  );
}

export function Thought({ item }: PluginTimelineItemProps<z.output<typeof thoughtData>>) {
  return (
    <StreamedText
      selectable
      text={item.data.text}
      phase={item.data.phase}
      style={{ opacity: 0.8 }}
    />
  );
}

export function ChatFooter({ theme, agentId, openScreen }: PluginChatFooterItemProps) {
  const look = useLook(theme);
  return (
    <Text
      testID="everywhere-chat-footer"
      style={look.muted}
      onPress={() => openScreen({ screenId: "details", params: { from: "chat", agentId } })}
    >
      Footer of the chat
    </Text>
  );
}

export function PopoverContent({ theme, close }: PluginButtonContentProps) {
  const look = useLook(theme);
  const [text, setText] = useState("");
  return (
    <View style={{ padding: 12, gap: 8 }} testID="everywhere-button-popover">
      <Text style={look.text}>The popover of a button</Text>
      <TextInput
        placeholder="Filter"
        placeholderTextColor={theme.colors.foregroundMuted}
        value={text}
        onChangeText={setText}
        onSubmitEditing={close}
        style={{ color: theme.colors.foreground }}
      />
    </View>
  );
}

function PillPopover({ theme, agentId }: PluginComposerPillPopoverProps) {
  const look = useLook(theme);
  return (
    <View style={{ padding: 12 }} testID="everywhere-pill-popover">
      <Text style={look.text}>{agentId ? "The popover of a pill" : "No agent"}</Text>
    </View>
  );
}

export function PillItem({ agentId, openPopover }: PluginComposerPillItemProps) {
  const drafts = useComposers({ agentId });
  return (
    <ComposerPill
      icon="Gauge"
      label={`${drafts.length} composer`}
      title="Usage"
      onPress={() => openPopover(PillPopover)}
    />
  );
}

const FRUIT = ["Apple", "Banana", "Cherry", "사과"].map((label) => ({ id: label, label }));

export function ComposerControls(_props: PluginComposerItemProps) {
  const composer = useComposer();
  const toast = useToast();
  const [fruit, setFruit] = useState<{ id: string; label: string } | null>(null);
  const on = composer.agent.metadata.everywhere === true;
  const size = composer.agent.metadata.size === "large" ? "large" : "small";
  return (
    <>
      <Toggle
        title="A toggle"
        icon="ShieldCheck"
        value={on}
        onValueChange={({ value }) => composer.setMetadata({ everywhere: value ? true : null })}
      />
      <Select
        title="A select"
        icon="Ruler"
        value={size}
        options={[
          { value: "small", label: "Small" },
          { value: "large", label: "Large", description: "Takes more room" },
        ]}
        onValueChange={({ value }) => composer.setMetadata({ size: value })}
      />
      <Combobox
        title="A combobox"
        icon="Cherry"
        value={fruit}
        search={async ({ query }) =>
          FRUIT.filter(({ label }) => label.toLowerCase().includes(query.toLowerCase()))
        }
        onSelect={({ item }) => setFruit(item)}
      />
      <Action
        title="An action"
        icon="WandSparkles"
        onPress={() => {
          composer.insertText("inserted by the plugin");
          toast.show(`In a composer: ${composer.context}`);
        }}
      />
    </>
  );
}

export function NewWorkspaceControls(_props: PluginNewWorkspaceItemProps) {
  const setup = useNewWorkspace();
  const issue = typeof setup.metadata.issue === "string" ? setup.metadata.issue : null;
  return (
    <>
      <Combobox
        title="Issue"
        icon="CircleDot"
        value={issue ? { id: issue, label: issue } : null}
        search={async ({ query }) =>
          FRUIT.filter(({ label }) => label.toLowerCase().includes(query.toLowerCase()))
        }
        onSelect={({ item }) => setup.setMetadata({ issue: item.id })}
      />
      <Toggle
        title="Worktree"
        icon="GitBranch"
        value={setup.isolation === "worktree"}
        onValueChange={({ value }) => setup.setIsolation(value ? "worktree" : "local")}
      />
    </>
  );
}
