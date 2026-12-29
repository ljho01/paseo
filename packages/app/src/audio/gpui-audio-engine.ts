import type {
  AudioEngine,
  AudioEngineCallbacks,
  AudioEngineOptions,
  AudioPlaybackSource,
} from "./audio-engine-types";

import {
  createAudioCaptureTwoWayAudio,
  playThroughAudioCapture,
  type AudioCaptureModule,
} from "./audio-capture-module";
import { createNativeAudioEngine } from "./native-audio-engine";
import { createPlaybackQueue } from "./playback";

const VOICE_UNAVAILABLE = "Voice mode is not available in the GPUI build on this system yet.";

/** Fails at initialization rather than capturing a question it cannot answer aloud. */
export function createVoiceUnavailableEngine(): AudioEngine {
  const unavailable = async (): Promise<never> => {
    throw new Error(VOICE_UNAVAILABLE);
  };
  return {
    initialize: unavailable,
    startCapture: unavailable,
    play: unavailable,
    async destroy() {},
    async stopCapture() {},
    stop() {},
    clearQueue() {},
    isPlaying: () => false,
    isMuted: () => false,
    toggleMute() {
      throw new Error(VOICE_UNAVAILABLE);
    },
  };
}

/**
 * The GPUI audio engine. Capture runs through the native engine that phones use. Playback goes to
 * the capture module, which plays every format at its own rate through the device it records from.
 *
 * The app creates the voice engine as it starts, so `loadCapture` only runs when an engine is used.
 */
export function createGpuiAudioEngine(
  loadCapture: () => AudioCaptureModule,
  callbacks: AudioEngineCallbacks,
  options?: AudioEngineOptions,
): AudioEngine {
  let capturing: AudioEngine | null = null;
  let destroyed = false;

  function captureEngine(): AudioEngine {
    if (destroyed) {
      throw new Error("Audio engine destroyed");
    }
    capturing ??= createNativeAudioEngine(
      {
        native: createAudioCaptureTwoWayAudio(loadCapture()),
        playEncodedAudio: async () => {
          throw new Error("Playback does not run through the capture engine.");
        },
      },
      callbacks,
      options,
    );
    return capturing;
  }

  const playback = createPlaybackQueue((audio: AudioPlaybackSource, signal: AbortSignal) =>
    playThroughAudioCapture(loadCapture(), audio, signal),
  );

  return {
    initialize: async () => captureEngine().initialize(),
    async destroy() {
      destroyed = true;
      playback.destroy();
      await capturing?.destroy();
    },
    startCapture: async () => captureEngine().startCapture(),
    async stopCapture() {
      await capturing?.stopCapture();
    },
    toggleMute: () => captureEngine().toggleMute(),
    isMuted: () => capturing?.isMuted() ?? false,
    play: playback.play,
    stop: playback.stop,
    clearQueue: playback.clearQueue,
    isPlaying: playback.isPlaying,
  };
}
