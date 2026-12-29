import * as Clipboard from "expo-clipboard";
import { terminalFileFromBase64, type TerminalFile } from ".";

/** The clipboard's image outside the web, where a paste event carries it. */
export async function readClipboardImage(): Promise<TerminalFile | null> {
  const image = await Clipboard.getImageAsync({ format: "png" });
  if (!image) {
    return null;
  }
  return terminalFileFromBase64({
    fileName: "clipboard.png",
    mimeType: "image/png",
    data: image.data.slice(image.data.indexOf(",") + 1),
  });
}
