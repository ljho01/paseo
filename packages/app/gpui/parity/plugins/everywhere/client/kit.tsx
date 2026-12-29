/* oxlint-disable react-perf/jsx-no-jsx-as-prop, react-perf/jsx-no-new-array-as-prop, react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import {
  openExternalUrl,
  type PluginScreenProps,
  useProjects,
  useRpc,
  useSettings,
  useSubscription,
} from "@getpaseo/plugin/client";
import {
  copyText,
  ExternalLink,
  FlatList,
  Icon,
  Loading,
  Markdown,
  Modal,
  ProjectIcon,
  ProviderIcon,
  ScrollView,
  StreamedText,
  TextInput,
  useToast,
} from "@getpaseo/plugin/client/ui";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import { Text, View } from "react-native";
import { appendCard, echo, notify, preferences, ticks, tone } from "../shared/contracts";
import { diamond } from "./icons";
import { PlainButton, Section, useLook } from "./look";

const MARKDOWN = `## Review

The checks **passed**, with *one* note and \`code\`.

- First
- 두 번째

| Name | State |
| --- | --- |
| lint | ok |

\`\`\`ts
const answer = 42;
\`\`\`

[Docs](https://paseo.sh/docs)`;

const CHIPS = Array.from({ length: 20 }, (_, index) => `Chip ${index + 1}`);
const ROWS = Array.from({ length: 50 }, (_, index) => `Row ${index + 1}`);

type PlayAudio = (source: { base64: string; mimeType: string }) => Promise<void>;

/** A screen with every component of the SDK that is not bound to one place. */
export function createKit(playAudio: PlayAudio) {
  return function Kit(props: PluginScreenProps) {
    const { theme } = props;
    const look = useLook(theme);
    return (
      <ScrollView testID="everywhere-kit" contentContainerStyle={{ padding: 24, gap: 20 }}>
        <Icons {...props} />
        <Section title="Text" theme={theme}>
          <Markdown>{MARKDOWN}</Markdown>
          <StreamedText text="Streamed text, complete." phase="complete" />
          <ExternalLink href="https://paseo.sh/docs" testID="everywhere-link">
            Open documentation
          </ExternalLink>
        </Section>
        <Section title="Input" theme={theme}>
          <Inputs theme={theme} />
        </Section>
        <Section title="Scrolling" theme={theme}>
          <ScrollView horizontal style={{ flexGrow: 0 }} testID="everywhere-chips">
            {CHIPS.map((chip) => (
              <View key={chip} style={[look.card, { marginRight: 8 }]}>
                <Text style={look.text}>{chip}</Text>
              </View>
            ))}
          </ScrollView>
          <FlatList
            testID="everywhere-list"
            style={{ height: 120 }}
            data={ROWS}
            keyExtractor={(row) => row}
            renderItem={({ item }) => <Text style={[look.text, { padding: 6 }]}>{item}</Text>}
          />
        </Section>
        <Section title="Actions" theme={theme}>
          <Actions {...props} playAudio={playAudio} />
        </Section>
        <Section title="Data" theme={theme}>
          <Data {...props} />
        </Section>
        <Section title="Loading" theme={theme}>
          <View style={{ height: 48 }}>
            <Loading />
          </View>
        </Section>
      </ScrollView>
    );
  };
}

function Icons({ theme }: PluginScreenProps) {
  const look = useLook(theme);
  const [project] = useProjects();
  const color = theme.colors.foreground;
  return (
    <Section title="Icons" theme={theme}>
      <View style={look.row}>
        <Icon name="Blocks" color={color} />
        <Icon name="Rocket" size={16} color={theme.colors.accent} />
        <Icon icon={{ svg: diamond }} size={32} color={theme.colors.statusSuccess} />
        <Icon name="NoSuchIcon" color={color} />
        <Icon name="Star" />
        <ProviderIcon provider="codex" size={18} color={color} />
        <ProviderIcon provider="claude" size={18} color={color} />
        <ProviderIcon provider="unknown" size={18} color={color} />
        {project ? <ProjectIcon project={project} size={18} testID="everywhere-project" /> : null}
      </View>
    </Section>
  );
}

function Inputs({ theme }: Pick<PluginScreenProps, "theme">) {
  const look = useLook(theme);
  const [text, setText] = useState("");
  const [lines, setLines] = useState("");
  const [last, setLast] = useState("none");
  const input = {
    borderWidth: 1,
    borderColor: theme.colors.border,
    borderRadius: 6,
    padding: 8,
    color: theme.colors.foreground,
  } as const;
  return (
    <>
      <TextInput
        testID="everywhere-input"
        placeholder="One line"
        placeholderTextColor={theme.colors.foregroundMuted}
        style={input}
        value={text}
        onChangeText={setText}
        onSubmitEditing={() => setLast("submit")}
        onKeyPress={({ nativeEvent }) => setLast(nativeEvent.key)}
        onFocus={() => setLast("focus")}
        onBlur={() => setLast("blur")}
      />
      <TextInput
        testID="everywhere-lines"
        multiline
        placeholder="Several lines"
        placeholderTextColor={theme.colors.foregroundMuted}
        style={[input, { minHeight: 64 }]}
        value={lines}
        onChangeText={setLines}
      />
      <Text testID="everywhere-input-state" style={look.muted}>
        {JSON.stringify({ text, lines, last })}
      </Text>
    </>
  );
}

/** Errors that nothing catches. None of them may end the app. */
function throwAll() {
  const fail = (where: string) => {
    throw new Error(`Thrown in ${where}`);
  };
  setTimeout(() => fail("a timer"), 0);
  requestAnimationFrame(() => fail("a frame"));
  queueMicrotask(() => fail("a microtask"));
  void Promise.reject(new Error("Rejected"));
  new Function("setTimeout(() => { throw new Error('Thrown in compiled code'); }, 0)")();
  fail("a press");
}

function Actions({ theme, openScreen, playAudio }: PluginScreenProps & { playAudio: PlayAudio }) {
  const look = useLook(theme);
  const toast = useToast();
  const [open, setOpen] = useState<"form" | "list" | null>(null);
  const [report, setReport] = useState("idle");
  const getTone = useRpc(tone);
  const send = useRpc(notify);
  const run = useCallback(async (name: string, work: () => Promise<unknown>) => {
    setReport(`${name}: running`);
    try {
      setReport(`${name}: ${JSON.stringify((await work()) ?? "done")}`);
    } catch (error) {
      setReport(`${name}: failed, ${error instanceof Error ? error.message : String(error)}`);
    }
  }, []);
  const close = useCallback((next: boolean) => {
    if (!next) setOpen(null);
  }, []);
  return (
    <>
      <View style={look.row}>
        <PlainButton
          testID="everywhere-toast"
          title="Toast"
          theme={theme}
          onPress={() => toast.show("Saved by the plugin", { variant: "success" })}
        />
        <PlainButton
          testID="everywhere-toast-error"
          title="Error toast"
          theme={theme}
          onPress={() => toast.error("The plugin failed")}
        />
        <PlainButton
          testID="everywhere-modal"
          title="Dialog"
          theme={theme}
          onPress={() => setOpen("form")}
        />
        <PlainButton
          testID="everywhere-modal-list"
          title="Dialog with a list"
          theme={theme}
          onPress={() => setOpen("list")}
        />
        <PlainButton
          testID="everywhere-copy"
          title="Copy"
          theme={theme}
          onPress={() => void run("copy", () => copyText("Copied by the plugin"))}
        />
        <PlainButton
          testID="everywhere-audio"
          title="Play a tone"
          theme={theme}
          onPress={() => void run("audio", async () => playAudio(await getTone({})))}
        />
        <PlainButton
          testID="everywhere-notify"
          title="Notify"
          theme={theme}
          onPress={() => void run("notify", () => send({ key: `k-${Date.now()}` }))}
        />
        <PlainButton
          testID="everywhere-open-url"
          title="Open a bad URL"
          theme={theme}
          onPress={() => void run("url", () => openExternalUrl("javascript:alert(1)"))}
        />
        <PlainButton
          testID="everywhere-details"
          title="Details"
          theme={theme}
          onPress={() => openScreen({ screenId: "details", params: { from: "kit" } })}
        />
        <PlainButton title="Disabled" theme={theme} disabled onPress={() => {}} />
        <PlainButton testID="everywhere-throw" title="Throw" theme={theme} onPress={throwAll} />
      </View>
      <Text testID="everywhere-report" style={look.muted}>
        {report}
      </Text>
      <Modal
        title={open === "list" ? "A long list" : "A form"}
        icon={<Icon name="PanelsTopLeft" size={16} color={theme.colors.foreground} />}
        open={open !== null}
        onOpenChange={close}
      >
        {open === "list" ? (
          <Modal.Content
            scrollable={false}
            style={{ backgroundColor: theme.colors.surface1 }}
            contentContainerStyle={{ padding: 0, gap: 0 }}
          >
            <FlatList
              testID="everywhere-modal-rows"
              style={{ flex: 1, minHeight: 0 }}
              data={ROWS}
              keyExtractor={(row) => row}
              renderItem={({ item }) => <Text style={[look.text, { padding: 16 }]}>{item}</Text>}
            />
          </Modal.Content>
        ) : (
          <Modal.Content>
            <Text style={look.text}>The body of the dialog.</Text>
            <Inputs theme={theme} />
            <PlainButton title="Done" theme={theme} onPress={() => setOpen(null)} />
          </Modal.Content>
        )}
      </Modal>
    </>
  );
}

function Data({ theme }: PluginScreenProps) {
  const look = useLook(theme);
  const callEcho = useRpc(echo);
  const append = useRpc(appendCard);
  const answer = useQuery({ queryKey: ["echo"], queryFn: () => callEcho({ text: "안녕" }) });
  const card = useMutation({ mutationFn: append });
  const [tick, setTick] = useState(0);
  const stream = useSubscription(ticks, { count: 3 }, (event) => setTick(event.tick));
  const settings = useSettings(preferences);
  return (
    <Text testID="everywhere-data" style={look.muted}>
      {JSON.stringify({
        echo: answer.data ?? answer.status,
        card: card.status,
        stream: stream.status,
        tick,
        settings: settings.status === "ready" ? settings.values : settings.status,
      })}
    </Text>
  );
}
