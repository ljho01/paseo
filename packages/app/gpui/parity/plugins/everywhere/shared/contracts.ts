import {
  defineAttachmentSource,
  defineRpc,
  defineSettings,
  defineSubscription,
} from "@getpaseo/plugin";
import { z } from "zod";

export const echo = defineRpc({
  name: "echo",
  input: z.object({ text: z.string() }),
  output: z.object({ text: z.string(), length: z.number() }),
});

/** A short tone as a WAV file, for `playAudio`. */
export const tone = defineRpc({
  name: "tone",
  input: z.object({}),
  output: z.object({ base64: z.string(), mimeType: z.string() }),
});

export const appendCard = defineRpc({
  name: "append-card",
  input: z.object({ agentId: z.string(), label: z.string() }),
  output: z.object({}),
});

export const notify = defineRpc({
  name: "notify",
  input: z.object({ key: z.string() }),
  output: z.object({ result: z.string() }),
});

export const ticks = defineSubscription({
  name: "ticks",
  input: z.object({ count: z.number() }),
  event: z.object({ tick: z.number() }),
});

export const preferences = defineSettings({
  id: "display",
  scope: "host",
  version: 1,
  schema: z.object({
    density: z.enum(["roomy", "tight"]).default("roomy"),
    badges: z.boolean().default(true),
    title: z.string().trim().min(1, "Enter a title").max(40).default("Everywhere"),
  }),
});

export const searchNotes = defineRpc({
  name: "notes.search",
  input: z.object({ query: z.string() }),
  output: z.object({
    items: z.array(
      z.object({
        id: z.string(),
        identifier: z.string(),
        title: z.string(),
        subtitle: z.string().optional(),
        url: z.string().url(),
        text: z.string(),
        resourceType: z.string(),
      }),
    ),
  }),
});

export const notes = defineAttachmentSource({
  id: "notes",
  title: "Note",
  icon: "NotebookPen",
  pickerTitle: "Attach a note",
  searchPlaceholder: "Search notes",
  search: searchNotes,
});
