import type { PluginScreenProps } from "@getpaseo/plugin/client";
import { Text, View } from "react-native";
import { useLook } from "./look";

export function Details({ theme, params }: PluginScreenProps) {
  const look = useLook(theme);
  return (
    <View style={look.screen}>
      <Text testID="everywhere-details-params" style={look.text}>
        {JSON.stringify(params)}
      </Text>
    </View>
  );
}

export function Broken(): never {
  throw new Error("This screen fails on purpose");
}
