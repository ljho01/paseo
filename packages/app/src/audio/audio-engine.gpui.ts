import { Platform } from "react-native";
import type { AudioEngine, AudioEngineCallbacks, AudioEngineOptions } from "./audio-engine-types";

import { createGpuiAudioEngine, createVoiceUnavailableEngine } from "./gpui-audio-engine";

export function createAudioEngine(
  callbacks: AudioEngineCallbacks,
  options?: AudioEngineOptions,
): AudioEngine {
  // The capture module plays audio on macOS only.
  if (Platform.OS !== "macos" && options?.captureMode !== "dictation") {
    return createVoiceUnavailableEngine();
  }
  return createGpuiAudioEngine(
    () => require("@react-native-gpui/audio-capture").default,
    callbacks,
    options,
  );
}
