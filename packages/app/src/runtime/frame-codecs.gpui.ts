import { FRAME_CODEC_DEFLATE_RAW, type FrameCodec } from "@getpaseo/protocol/frame-transport";

interface CompressionModule {
  deflateRaw(input: ArrayBuffer): Promise<ArrayBuffer>;
  inflateRaw(input: ArrayBuffer, maxOutputBytes: number): Promise<ArrayBuffer>;
}

// Belongs to `packages/app/gpui`, whose dependencies the app's own type check does not load.
const Compression: CompressionModule =
  require("../../gpui/desktop/src/NativePaseoCompression").default;

/** The bytes of a view as a buffer of their own. */
function exactBuffer(view: Uint8Array): ArrayBuffer {
  const { buffer, byteOffset, byteLength } = view;
  if (buffer instanceof ArrayBuffer && byteOffset === 0 && byteLength === buffer.byteLength) {
    return buffer;
  }
  return view.slice().buffer as ArrayBuffer;
}

const CODECS: readonly FrameCodec[] = [
  {
    id: FRAME_CODEC_DEFLATE_RAW,
    encode: async (input) => new Uint8Array(await Compression.deflateRaw(exactBuffer(input))),
    decode: async (input, maxOutputBytes) =>
      new Uint8Array(await Compression.inflateRaw(exactBuffer(input), maxOutputBytes)),
  },
];

/** The desktop app's codecs, which run in Rust off the JavaScript thread. */
export function createAppFrameCodecs(): readonly FrameCodec[] {
  return CODECS;
}
