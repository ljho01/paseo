/* oxlint-disable react-perf/jsx-no-new-object-as-prop -- Written as plugin authors write it. */
import type { PluginScreenProps } from "@getpaseo/plugin/client";
import { useEffect, useState } from "react";
import { ScrollView, Text } from "react-native";
import { reachFiles } from "./files";
import { reach } from "./reach";

// A server of the script that reads this report. It answers with what it was sent.
const ECHO = "http://127.0.0.1:6771/";

export function Report({ theme, params }: PluginScreenProps) {
  const style = { color: theme.colors.foreground, fontSize: 12 };
  const [files, setFiles] = useState("");
  useEffect(() => {
    void reachFiles("file:///etc/shells", ECHO).then(setFiles);
  }, []);
  return (
    <ScrollView contentContainerStyle={{ padding: 24, gap: 24 }}>
      <Text testID="reach-files" style={style}>
        {files}
      </Text>
      <Text testID="reach-early" style={style}>
        {params.early}
      </Text>
      <Text testID="reach-now" style={style}>
        {reach()}
      </Text>
    </ScrollView>
  );
}
