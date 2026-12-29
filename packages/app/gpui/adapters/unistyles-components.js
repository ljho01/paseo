import { use } from "react";
import { jsx } from "react/jsx-runtime";
import * as RN from "react-native";
import TextInputState from "react-native/Libraries/Components/TextInput/TextInputState";
import TextAncestorContext from "react-native/Libraries/Text/TextAncestorContext";
import { InterfaceFontContext, createUnistylesElement } from "./unistyles";

// `numberOfLines={1}` is `white-space: nowrap` on web, where text with line breaks goes on one
// line. React Native would show the first of its lines.
function onOneLine(children) {
  if (Array.isArray(children)) return children.map(onOneLine);
  return typeof children === "string" ? children.replace(/[ \t\r\n]{2,}|[\t\r\n]/g, " ") : children;
}

// React Native has no font cascade, so the interface font goes under the style of every text
// that is not inside another one, as the rule in `src/appearance/apply-root-font.web.ts` does on
// web. Text that names a family of its own, code above all, keeps it.
function withInterfaceFont(Component) {
  const Themed = createUnistylesElement(Component);
  return function TextInInterfaceFont(given) {
    const props =
      given.numberOfLines === 1 ? { ...given, children: onOneLine(given.children) } : given;
    const fontFamily = use(InterfaceFontContext);
    if (fontFamily === null || use(TextAncestorContext)) return Themed(props);
    return Themed({ ...props, style: [{ fontFamily }, props.style] });
  };
}

// What React Native's `View` translates for the native view.
const TRANSLATED_VIEW_PROPS = new Set([
  "accessibilityState",
  "accessibilityValue",
  "aria-busy",
  "aria-checked",
  "aria-disabled",
  "aria-expanded",
  "aria-hidden",
  "aria-label",
  "aria-labelledby",
  "aria-live",
  "aria-selected",
  "aria-valuemax",
  "aria-valuemin",
  "aria-valuenow",
  "aria-valuetext",
  "id",
  "tabIndex",
]);

// A view is most of what the app mounts, so it has no component of React Native's below the
// themed one. Either way this returns the native view, so a prop that comes or goes later does not
// mount the view anew.
function DirectView(props) {
  let translated = use(TextAncestorContext);
  for (const name in props) translated ||= TRANSLATED_VIEW_PROPS.has(name);
  if (!translated) return jsx(RN.unstable_NativeView, props);
  const { ref = null, ...viewProps } = props;
  return RN.View.render(viewProps, ref);
}

export const View = createUnistylesElement(RN.View, undefined, DirectView);
export const Text = withInterfaceFont(RN.Text);
export const ScrollView = createUnistylesElement(RN.ScrollView);
export const TextInput = withInterfaceFont(RN.TextInput);
// Shared code asks `TextInput.State` which input has focus. The GPUI renderer tracks that
// but does not set the static, and the wrapper above would not carry it.
TextInput.State = TextInputState;
export const Pressable = createUnistylesElement(RN.Pressable);
// Shared code also calls the image loader through the component.
const {
  getSize,
  getSizeWithHeaders,
  prefetch,
  prefetchWithMetadata,
  queryCache,
  resolveAssetSource,
} = RN.Image;
export const Image = Object.assign(createUnistylesElement(RN.Image), {
  getSize,
  getSizeWithHeaders,
  prefetch,
  prefetchWithMetadata,
  queryCache,
  resolveAssetSource,
});
export const ImageBackground = createUnistylesElement(RN.ImageBackground);
export const FlatList = createUnistylesElement(RN.FlatList);
export const SectionList = createUnistylesElement(RN.SectionList);
export const TouchableOpacity = createUnistylesElement(RN.TouchableOpacity);
export const TouchableHighlight = createUnistylesElement(RN.TouchableHighlight);
export const TouchableWithoutFeedback = createUnistylesElement(RN.TouchableWithoutFeedback);
export const ActivityIndicator = createUnistylesElement(RN.ActivityIndicator);
export const KeyboardAvoidingView = createUnistylesElement(RN.KeyboardAvoidingView);
export const SafeAreaView = createUnistylesElement(RN.SafeAreaView);
export const Switch = createUnistylesElement(RN.Switch);
export const RefreshControl = createUnistylesElement(RN.RefreshControl);
export const VirtualizedList = createUnistylesElement(RN.VirtualizedList);
export const StatusBar = RN.StatusBar;
export const Animated = {
  ...RN.Animated,
  View: createUnistylesElement(RN.Animated.View),
  Text: withInterfaceFont(RN.Animated.Text),
  ScrollView: createUnistylesElement(RN.Animated.ScrollView),
  Image: createUnistylesElement(RN.Animated.Image),
};
