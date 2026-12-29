/* oxlint-disable import/no-unassigned-import -- Install runtime globals before app modules evaluate. */
import "./bootstrap";
import { getPermission } from "@react-native-gpui/audio-capture";
import { AppRegistry, Platform } from "react-native";
import { createAudioEngine } from "../src/audio/audio-engine.gpui";

AppRegistry.registerComponent("Paseo", () => () => null);

const PLAYBACK_RATE = 24_000;

// The module must be registered in the real binary, and Paseo's engines must drive it. The test
// names the outcome its host produces: "started", or "refused <reason>" with the
// AudioCaptureStartError reason the module's error code maps to.
async function dictate() {
  const engine = createAudioEngine(
    { onCaptureData() {}, onVolumeLevel() {} },
    { captureMode: "dictation" },
  );
  try {
    await engine.startCapture();
    return "started";
  } catch (error) {
    if (error?.name !== "AudioCaptureStartError") throw error;
    return `refused ${error.reason}`;
  } finally {
    await engine.destroy();
  }
}

/** Half a second of a tone at a quarter of full scale, as the daemon sends speech. */
function spokenClip() {
  const samples = new Int16Array(PLAYBACK_RATE / 2);
  for (let i = 0; i < samples.length; i += 1) {
    samples[i] = Math.round(8_192 * Math.sin((2 * Math.PI * 440 * i) / PLAYBACK_RATE));
  }
  return {
    size: samples.byteLength,
    type: `audio/pcm;rate=${PLAYBACK_RATE};bits=16`,
    arrayBuffer: async () => samples.buffer,
  };
}

// The microphone is a second of a tone, which must arrive while the clip plays.
async function converse() {
  let loudest = 0;
  let bytes = 0;
  const engine = createAudioEngine({
    onCaptureData: (pcm) => {
      bytes += pcm.byteLength;
    },
    onVolumeLevel: (level) => {
      loudest = Math.max(loudest, level);
    },
  });
  try {
    await engine.initialize();
    await engine.startCapture();
    const seconds = await engine.play(spokenClip());
    if (Math.abs(seconds - 0.5) > 0.01) throw new Error(`played ${seconds} s`);
    if (loudest < 0.3) throw new Error(`the microphone reached ${loudest}`);
    if (bytes === 0) throw new Error("nothing was recorded");
  } finally {
    await engine.destroy();
  }
}

async function run() {
  const permission = await getPermission();
  if (!["granted", "denied", "undetermined"].includes(permission)) {
    throw new Error(`unexpected permission ${permission}`);
  }
  console.log(`AUDIO_CAPTURE_REGRESSION_PASS permission ${permission}`);
  console.log(`AUDIO_CAPTURE_REGRESSION_PASS dictation ${await dictate()}`);
  if (Platform.OS === "macos") {
    await converse();
    console.log("AUDIO_CAPTURE_REGRESSION_PASS voice heard and played");
  } else {
    const refused = await converse().then(
      () => false,
      () => true,
    );
    if (!refused) throw new Error("voice mode started without playback");
    console.log("AUDIO_CAPTURE_REGRESSION_PASS voice unavailable");
  }
  console.log("AUDIO_CAPTURE_REGRESSION_COMPLETE");
}
setTimeout(() => {
  run().catch((error) => console.error(`AUDIO_CAPTURE_REGRESSION_FAIL ${error.message}`));
}, 0);
