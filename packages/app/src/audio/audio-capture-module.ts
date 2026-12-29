import { Buffer } from "buffer";

import {
  AudioCaptureStartError,
  microphonePermissionDenied,
  type AudioPlaybackSource,
} from "./audio-engine-types";
import type { NativeAudioEngineDeps } from "./native-audio-engine";
import { parsePcmSampleRate } from "./pcm";

type Permission = "granted" | "denied" | "undetermined";

interface Subscription {
  remove(): void;
}

/** The surface of `@react-native-gpui/audio-capture` the adapter drives. */
export interface AudioCaptureModule {
  getPermission(): Promise<Permission>;
  requestPermission(): Promise<Permission>;
  start(options: { voiceProcessing: boolean; chunkSamples: number }): Promise<void>;
  stop(): Promise<void>;
  /** Resolves with the length in seconds once played. Without `pcmSampleRate` the audio is a file. */
  play(
    audio: ArrayBuffer,
    options: { pcmSampleRate?: number; signal: AbortSignal },
  ): Promise<number>;
  /** `data` is base64 of 16 kHz mono PCM16 little-endian. */
  onMicrophoneData(listener: (event: { data: string }) => void): Subscription;
  onInputVolumeLevelData(listener: (event: { data: number }) => void): Subscription;
  onCaptureError(listener: (event: { code: string; message: string }) => void): Subscription;
}

type TwoWayAudio = NativeAudioEngineDeps["native"];

// Electron records with the browser's echo cancellation, noise suppression and gain control, in
// buffers of 4096 samples at 48 kHz.
const CAPTURE_OPTIONS = { voiceProcessing: true, chunkSamples: 1365 };

const DEFAULT_PCM_RATE = 24000;

function startFailureFor(error: unknown): AudioCaptureStartError {
  const code = (error as { code?: unknown } | null)?.code;
  if (code === "E_AUDIO_CAPTURE_PERMISSION_DENIED") {
    return microphonePermissionDenied(error);
  }
  if (code === "E_AUDIO_CAPTURE_NO_INPUT_DEVICE") {
    return new AudioCaptureStartError("noMicrophone", "No microphone was found.", {
      cause: error,
    });
  }
  return new AudioCaptureStartError("startFailed", "Microphone capture could not start.", {
    cause: error,
  });
}

/**
 * The microphone is one device per app, shared by every engine over it. Each engine holds it under
 * its own token, so a stop only gives back what that engine took: a late stop from a destroyed
 * engine can never close a microphone a newer engine opened.
 */
interface CaptureDevice {
  /** The device opens and closes asynchronously; running those calls in order keeps a stop issued
   * while it is still opening from being lost. */
  run<T>(operation: () => Promise<T>): Promise<T>;
  readonly holders: Set<symbol>;
}

const devices = new WeakMap<AudioCaptureModule, CaptureDevice>();

function deviceFor(capture: AudioCaptureModule): CaptureDevice {
  let device = devices.get(capture);
  if (!device) {
    let operations: Promise<unknown> = Promise.resolve();
    device = {
      holders: new Set(),
      run<T>(operation: () => Promise<T>): Promise<T> {
        const result = operations.then(operation);
        operations = result.catch(() => undefined);
        return result;
      },
    };
    devices.set(capture, device);
  }
  return device;
}

/** Plays through the device that records, so the echo of the clip is removed from the recording. */
export async function playThroughAudioCapture(
  capture: AudioCaptureModule,
  audio: AudioPlaybackSource,
  signal: AbortSignal,
): Promise<number> {
  const bytes = await audio.arrayBuffer();
  const type = audio.type.toLowerCase();
  const pcmSampleRate = type.startsWith("audio/pcm")
    ? (parsePcmSampleRate(type) ?? DEFAULT_PCM_RATE)
    : undefined;
  if (signal.aborted) throw new Error("Playback stopped");
  try {
    return await capture.play(bytes, { pcmSampleRate, signal });
  } catch (error) {
    if (signal.aborted) throw new Error("Playback stopped", { cause: error });
    throw error;
  }
}

/**
 * Presents `@react-native-gpui/audio-capture` as the two-way audio module the native audio engine
 * drives, so voice mode and dictation reuse the engine unchanged. Capture only: clips go through
 * {@link playThroughAudioCapture}, which needs neither the engine's session nor its 16 kHz output.
 * Each call returns the view one engine owns; views over the same module share its device.
 */
export function createAudioCaptureTwoWayAudio(capture: AudioCaptureModule): TwoWayAudio {
  const device = deviceFor(capture);
  const token = Symbol("audio-capture-holder");

  function addListener(
    event: "onMicrophoneData",
    listener: (event: { data: Uint8Array }) => void,
  ): Subscription;
  function addListener(
    event: "onInputVolumeLevelData",
    listener: (event: { data: number }) => void,
  ): Subscription;
  function addListener(
    event: "onAudioInterruption",
    listener: (event: { data: string }) => void,
  ): Subscription;
  function addListener(event: string, listener: (event: never) => void): Subscription {
    switch (event) {
      case "onMicrophoneData":
        return capture.onMicrophoneData(({ data }) =>
          (listener as (event: { data: Uint8Array }) => void)({
            data: Buffer.from(data, "base64"),
          }),
        );
      case "onInputVolumeLevelData":
        return capture.onInputVolumeLevelData(listener as (event: { data: number }) => void);
      case "onAudioInterruption":
        // A device that fails while capturing has stopped, so nobody holds it any more; the
        // engine treats that as blocked.
        return capture.onCaptureError(() => {
          device.holders.clear();
          (listener as (event: { data: string }) => void)({ data: "blocked" });
        });
      default:
        throw new Error(`Unsupported audio capture event: ${event}`);
    }
  }

  async function open(): Promise<boolean> {
    try {
      await device.run(async () => {
        await capture.start(CAPTURE_OPTIONS);
        device.holders.add(token);
      });
    } catch (error) {
      throw startFailureFor(error);
    }
    return true;
  }

  async function close(): Promise<boolean> {
    await device
      .run(async () => {
        if (device.holders.delete(token) && device.holders.size === 0) {
          await capture.stop();
        }
      })
      .catch(() => undefined);
    return false;
  }

  const playbackElsewhere = () => {
    throw new Error("Clips are played by playThroughAudioCapture.");
  };

  return {
    async initialize() {
      return true;
    },
    // Every engine gives back the capture it took, so there is nothing left to free here.
    tearDown() {},
    startDictation: open,
    toggleRecording: (value) => (value ? open() : close()),
    releaseAudioSession() {},
    async getMicrophonePermissionsAsync() {
      return { granted: (await capture.getPermission()) === "granted" };
    },
    async requestMicrophonePermissionsAsync() {
      return { granted: (await capture.requestPermission()) === "granted" };
    },
    addExpoTwoWayAudioEventListener: addListener,
    playPCMData: playbackElsewhere,
    resumePlayback: playbackElsewhere,
    stopPlayback: playbackElsewhere,
  };
}
