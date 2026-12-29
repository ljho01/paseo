import { useMemo } from "react";
// oxlint-disable-next-line paseo/no-raw-pressable -- The empty space behind the composer has no pressed look.
import { Keyboard, Pressable, type ViewProps } from "react-native";

const NO_HAND = { cursor: "auto" } as const;

/** Drops the focus as on phones. It is no control: the mouse gets no hand and Tab skips it. */
export function ComposerDockBackground({ style, ...props }: ViewProps) {
  const pressableStyle = useMemo(() => [style, NO_HAND], [style]);
  return (
    <Pressable
      {...props}
      accessible={false}
      focusable={false}
      onPress={Keyboard.dismiss}
      style={pressableStyle}
    />
  );
}
