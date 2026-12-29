const RATE = 16_000;
const SAMPLES = RATE / 4;

/** A quarter of a second of 440 Hz as a mono WAV file, in base64. */
export function toneFile(): string {
  const data = Buffer.alloc(SAMPLES * 2);
  for (let index = 0; index < SAMPLES; index += 1) {
    data.writeInt16LE(Math.round(Math.sin((index / RATE) * 440 * 2 * Math.PI) * 8000), index * 2);
  }
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + data.length, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(RATE, 24);
  header.writeUInt32LE(RATE * 2, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(data.length, 40);
  return Buffer.concat([header, data]).toString("base64");
}
