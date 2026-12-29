// What a daemon needs for voice mode and dictation without any model: a speech service that hears
// one fixed sentence and speaks in a tone, and an agent that says its answer aloud.
import { writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";

export const TRANSCRIPT = "How does the parser collect its errors?";
/** Two sentences, so the daemon sends two clips. */
export const ANSWER =
  "The parser keeps every token that it does not know. It returns them as a list of messages.";

const TTS_RATE = 24_000;
const TONE = 440;
/** About as long as a voice needs for the text. */
const SECONDS_PER_CHARACTER = 0.06;

export const VOICE_PROVIDER = {
  "parity-voice": {
    extends: "acp",
    label: "Voice fixture",
    command: [process.execPath, path.join(import.meta.dirname, "voice-agent.mjs")],
  },
};

export const VOICE_AGENTS = [
  { title: "Talk about the parser", prompt: "Hello", provider: "parity-voice" },
];

/** Turn detection is the daemon's own, whose model ships with it. */
export const VOICE_FEATURES = {
  dictation: { enabled: true, stt: { provider: "openai" } },
  voiceMode: {
    enabled: true,
    turnDetection: { provider: "local" },
    stt: { provider: "openai" },
    tts: { provider: "openai" },
  },
};

export function voiceEnvironment(speechUrl) {
  return {
    // What the environment sets, the settings show as locked.
    PASEO_DICTATION_ENABLED: undefined,
    PASEO_VOICE_MODE_ENABLED: undefined,
    PASEO_DICTATION_STT_PROVIDER: undefined,
    PASEO_VOICE_TURN_DETECTION_PROVIDER: undefined,
    PASEO_VOICE_STT_PROVIDER: undefined,
    PASEO_VOICE_TTS_PROVIDER: undefined,
    OPENAI_API_KEY: "parity",
    OPENAI_BASE_URL: speechUrl,
  };
}

/** Serves OpenAI's speech routes. Every recording it is sent stays in `folder` as `heard-<n>.wav`. */
export async function startSpeechServer(folder) {
  let heard = 0;
  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const body = Buffer.concat(chunks);
    if (request.url.endsWith("/audio/transcriptions")) {
      heard += 1;
      await writeFile(path.join(folder, `heard-${heard}.wav`), filePart(body));
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify({ text: TRANSCRIPT }));
      return;
    }
    if (request.url.endsWith("/audio/speech")) {
      response.setHeader("content-type", "audio/pcm");
      response.end(tone(JSON.parse(body.toString()).input.length * SECONDS_PER_CHARACTER));
      return;
    }
    response.statusCode = 404;
    response.end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  server.unref();
  return `http://127.0.0.1:${server.address().port}/v1`;
}

/** The WAV file inside a multipart form. */
function filePart(body) {
  const start = body.indexOf("RIFF");
  if (start === -1) return body;
  return body.subarray(start, start + 8 + body.readUInt32LE(start + 4));
}

function tone(seconds) {
  const pcm = Buffer.alloc(Math.round(seconds * TTS_RATE) * 2);
  for (let i = 0; i < pcm.length / 2; i++) {
    pcm.writeInt16LE(Math.round(8192 * Math.sin((2 * Math.PI * TONE * i) / TTS_RATE)), i * 2);
  }
  return pcm;
}
