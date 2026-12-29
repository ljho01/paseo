import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { runNativeFixture } from "./native-fixture";

const binary = process.env.PASEO_GPUI_TEST_BINARY;
const isMac = process.platform === "darwin";
// On macOS the module takes files for the devices. The headless Linux host has no microphone; a
// host with one sets this to "started".
const expectedCapture = isMac
  ? "started"
  : (process.env.PASEO_GPUI_TEST_AUDIO_CAPTURE ?? "refused noMicrophone");

const WAV_HEADER_BYTES = 44;
let audioFolder = "";

/** A second of a tone as mono 16-bit WAV. */
function toneWav(sampleRate: number): Buffer {
  const wav = Buffer.alloc(WAV_HEADER_BYTES + sampleRate * 2);
  wav.write("RIFF", 0);
  wav.writeUInt32LE(wav.length - 8, 4);
  wav.write("WAVEfmt ", 8);
  wav.writeUInt32LE(16, 16);
  wav.writeUInt16LE(1, 20);
  wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(sampleRate, 24);
  wav.writeUInt32LE(sampleRate * 2, 28);
  wav.writeUInt16LE(2, 32);
  wav.writeUInt16LE(16, 34);
  wav.write("data", 36);
  wav.writeUInt32LE(sampleRate * 2, 40);
  for (let i = 0; i < sampleRate; i += 1) {
    const sample = Math.round(8_192 * Math.sin((2 * Math.PI * 440 * i) / sampleRate));
    wav.writeInt16LE(sample, WAV_HEADER_BYTES + i * 2);
  }
  return wav;
}

function peakOf(wav: Buffer): number {
  let peak = 0;
  for (let offset = WAV_HEADER_BYTES; offset + 1 < wav.length; offset += 2) {
    peak = Math.max(peak, Math.abs(wav.readInt16LE(offset)));
  }
  return peak;
}

beforeAll(() => {
  audioFolder = mkdtempSync(path.join(tmpdir(), "paseo-audio-"));
  writeFileSync(path.join(audioFolder, "input.wav"), toneWav(16_000));
});

afterAll(() => rmSync(audioFolder, { recursive: true, force: true }));

test.skipIf(!binary)(
  "the packaged binary records for dictation and records and plays for voice mode",
  async () => {
    const output = await runNativeFixture(binary!, {
      fixture: "audio-capture-regression.fixture.js",
      name: "audio-capture",
      globals: {},
      completeMarker: "AUDIO_CAPTURE_REGRESSION_COMPLETE",
      failMarker: "AUDIO_CAPTURE_REGRESSION_FAIL",
      timeoutMs: 60_000,
      env: { RN_GPUI_FAKE_AUDIO: audioFolder },
    });
    expect(output).toMatch(
      /AUDIO_CAPTURE_REGRESSION_PASS permission (granted|denied|undetermined)/,
    );
    expect(output).toContain(`AUDIO_CAPTURE_REGRESSION_PASS dictation ${expectedCapture}\n`);
    if (!isMac) {
      expect(output).toContain("AUDIO_CAPTURE_REGRESSION_PASS voice unavailable\n");
      return;
    }
    expect(output).toContain("AUDIO_CAPTURE_REGRESSION_PASS voice heard and played\n");
    // A quarter of full scale, as the fixture plays it.
    const peak = peakOf(readFileSync(path.join(audioFolder, "output.wav")));
    expect(peak).toBeGreaterThan(8_000);
    expect(peak).toBeLessThan(8_400);
  },
  180_000,
);
