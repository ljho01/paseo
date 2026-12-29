/**
 * Keeps plugin code away from the app's native modules. A bundle runs in the engine of the app, where
 * those modules read files, start processes and hold the hosts' keys. In the Electron app none of
 * them is within a page's reach.
 */
// eslint-disable-next-line no-restricted-imports -- Reads the modules that hold on to the native ones.
import * as ReactNative from "react-native";
import { classifyLink } from "@getpaseo/protocol/link-classification";
import { openExternalUrl } from "@/utils/open-external-url";

/**
 * React Native's exports for plugins: components, hooks and APIs that only draw, measure or listen.
 * An export that is not listed is missing, as it is in React Native Web, so that a later version of
 * React Native does not hand plugins something nobody has looked at.
 */
const GIVEN = new Set([
  "AccessibilityInfo",
  "ActionSheetIOS",
  "ActivityIndicator",
  "Alert",
  "Animated",
  "AppRegistry",
  "AppState",
  "Appearance",
  "BackHandler",
  "Button",
  "Clipboard",
  "DeviceInfo",
  "Dimensions",
  "DrawerLayoutAndroid",
  "DynamicColorIOS",
  "Easing",
  "EventEmitter",
  "FlatList",
  "I18nManager",
  "Image",
  "ImageBackground",
  "InputAccessoryView",
  "InteractionManager",
  "Keyboard",
  "KeyboardAvoidingView",
  "LayoutAnimation",
  "LogBox",
  "Modal",
  "PanResponder",
  "PermissionsAndroid",
  "PixelRatio",
  "Platform",
  "PlatformColor",
  "Pressable",
  "ProgressBarAndroid",
  "ReactNativeVersion",
  "RefreshControl",
  "RootTagContext",
  "SafeAreaView",
  "ScrollView",
  "SectionList",
  "Share",
  "StatusBar",
  "StyleSheet",
  "Switch",
  "Systrace",
  "Text",
  "TextInput",
  "ToastAndroid",
  "Touchable",
  "TouchableHighlight",
  "TouchableNativeFeedback",
  "TouchableOpacity",
  "TouchableWithoutFeedback",
  "UIManager",
  "UTFSequence",
  "Vibration",
  "View",
  "VirtualizedList",
  "VirtualizedSectionList",
  "experimental_LayoutConformance",
  "findNodeHandle",
  "processColor",
  "unstable_batchedUpdates",
  "useAnimatedColor",
  "useAnimatedValue",
  "useAnimatedValueXY",
  "useColorScheme",
  "usePressability",
  "useWindowDimensions",
]);

type EmitterClass = new () => object;

/** Links leave the app the way the app's own do. Links that open Paseo can hold a host's keys. */
const linking = {
  openURL: (url: string): Promise<void> => openExternalUrl(url),
  canOpenURL: (url: string): Promise<boolean> =>
    Promise.resolve(classifyLink(url).kind !== "block"),
  getInitialURL: (): Promise<string | null> => Promise.resolve(null),
  openSettings: (): Promise<void> => Promise.resolve(),
  addEventListener: () => ({ remove: () => undefined }),
};

/** The `react-native` that plugins import. */
export function limitReactNative(source: Record<string, unknown>): Record<string, unknown> {
  const limited: Record<string, unknown> = {};
  for (const [name, descriptor] of Object.entries(Object.getOwnPropertyDescriptors(source))) {
    if (GIVEN.has(name)) Object.defineProperty(limited, name, descriptor);
  }
  // The app's native modules send their events through the emitter of React Native, so plugins get
  // one of their own.
  const Emitter = source.EventEmitter as EmitterClass;
  class NativeEventEmitter extends Emitter {}
  const emitter = new Emitter();
  return Object.defineProperties(limited, {
    NativeModules: { enumerable: true, value: Object.freeze({}) },
    NativeEventEmitter: { enumerable: true, value: NativeEventEmitter },
    DeviceEventEmitter: { enumerable: true, value: emitter },
    NativeAppEventEmitter: { enumerable: true, value: emitter },
    Linking: { enumerable: true, value: Object.freeze(linking) },
  });
}

/** Globals that look up native modules, load native libraries, or drive the engine. */
const NATIVE_GLOBALS = [
  "nativeModuleProxy",
  "__turboModuleProxy",
  "__fbGenNativeModule",
  "_requireNodeLibrary",
  "_startProfiling",
  "_stopProfiling",
];

/** Metro's globals, which give any module of the app. Its development client needs them. */
const MODULE_GLOBALS = ["__r", "__d", "__c", "__registerSegment", "__fetchSegment"];

/** Runs before the first plugin does. */
export function closeNativeAccess(
  scope: object = globalThis,
  source: Record<string, unknown> = ReactNative as unknown as Record<string, unknown>,
): void {
  // Both keep the lookup they find when they are first read. The app needs them after this.
  void source.NativeModules;
  void source.TurboModuleRegistry;
  for (const name of __DEV__ ? NATIVE_GLOBALS : [...NATIVE_GLOBALS, ...MODULE_GLOBALS]) {
    Reflect.deleteProperty(scope, name);
  }
}
