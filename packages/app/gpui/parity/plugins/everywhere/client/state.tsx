/* oxlint-disable react-perf/jsx-no-new-function-as-prop, react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import {
  defineTranslations,
  getPaseoClient,
  type PluginScreenProps,
  useAgents,
  useHosts,
  usePaseo,
  useProjects,
  useTerminals,
  useTranslation,
  useWorkspaces,
} from "@getpaseo/plugin/client";
import { useQuery } from "@tanstack/react-query";
import { Dimensions, Platform, ScrollView, Text, useWindowDimensions } from "react-native";
import { PlainButton, useLook } from "./look";

export const messages = defineTranslations({
  resources: {
    en: { title: "State", count_one: "{{count}} agent", count_other: "{{count}} agents" },
    ko: { title: "상태", count_one: "에이전트 {{count}}개", count_other: "에이전트 {{count}}개" },
  },
});

/** What the hooks answer, as text that both apps can be compared by. */
export function State({ theme, host, layout, params, navigation, openScreen }: PluginScreenProps) {
  const look = useLook(theme);
  const paseo = usePaseo();
  const hosts = useHosts();
  const { t, locale } = useTranslation(messages);
  const agents = useAgents();
  const workspaces = useWorkspaces();
  const projects = useProjects();
  const terminals = useTerminals();
  const window = useWindowDimensions();
  const listed = useQuery({
    queryKey: ["agents"],
    queryFn: async () => (await paseo.agents.list()).entries.length,
  });
  const other = useQuery({
    queryKey: ["other", host.id],
    queryFn: async () => (await getPaseoClient(host.id).agents.list()).entries.length,
  });
  return (
    <ScrollView contentContainerStyle={{ padding: 24, gap: 12 }}>
      <Text testID="everywhere-state" style={look.text}>
        {JSON.stringify(
          {
            title: t("title"),
            locale,
            count: t("count", { count: agents.length }),
            host: host.label,
            hosts: hosts.length,
            layout,
            params,
            navigation: Object.keys(navigation ?? {}).sort(),
            platform: {
              os: Platform.OS,
              select: Platform.select({
                web: "web",
                native: "native",
                ios: "ios",
                default: "default",
              }),
              selectWithoutNative: Platform.select({ web: "web", ios: "ios", default: "default" }),
            },
            sameWindow: window.width === Dimensions.get("window").width,
            workspaces: workspaces.length,
            projects: projects.length,
            terminals: terminals.length,
            listed: listed.data ?? listed.status,
            other: other.data ?? other.status,
          },
          null,
          2,
        )}
      </Text>
      <PlainButton
        title="Kit"
        theme={theme}
        onPress={() => openScreen({ screenId: "kit", params: {} })}
      />
    </ScrollView>
  );
}
