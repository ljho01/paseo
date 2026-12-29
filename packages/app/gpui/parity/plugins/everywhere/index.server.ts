import type { PluginServerContext } from "@getpaseo/plugin/server";
import { findNotes } from "./server/notes";
import { toneFile } from "./server/tone";
import {
  appendCard,
  echo,
  notify,
  preferences,
  searchNotes,
  ticks,
  tone,
} from "./shared/contracts";

export default function contribute(server: PluginServerContext) {
  server.registerSettings(preferences);
  server.handle(echo, ({ text }) => ({ text, length: text.length }));
  server.handle(tone, () => ({ base64: toneFile(), mimeType: "audio/wav" }));
  server.handle(searchNotes, ({ query }) => ({ items: findNotes(query) }));
  server.handle(appendCard, async ({ agentId, label }, { paseo }) => {
    await paseo.agents.ref(agentId).timeline.append({
      type: "plugin",
      id: "card",
      kind: "card",
      version: 1,
      data: { label, phase: "complete" },
    });
    return {};
  });
  server.handle(notify, async ({ key }) => {
    const result = await server.notifications.send({
      title: "Everywhere",
      body: "Sent by the fixture plugin",
      key,
      open: { type: "screen", screenId: "details", params: { from: "notification" } },
      data: { from: "notification" },
    });
    return { result: JSON.stringify(result) };
  });
  server.handle(ticks, ({ count }, { push, signal }) => {
    let tick = 0;
    const timer = setInterval(() => {
      tick += 1;
      void push({ tick });
      if (tick >= count) clearInterval(timer);
    }, 50);
    signal.addEventListener("abort", () => clearInterval(timer), { once: true });
  });
  return () => {};
}
