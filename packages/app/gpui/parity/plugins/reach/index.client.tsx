import type { PluginClientContext } from "@getpaseo/plugin/client";
import { reach } from "./client/reach";
import { Report } from "./client/report";

export default function contribute(client: PluginClientContext) {
  // As the bundle runs, before any component of it is on screen.
  const early = reach();
  client.addScreen({ id: "report", title: "Reach", Component: Report });
  client.addCommandCenterItem({
    id: "report",
    title: "Reach report",
    icon: "Radar",
    context: "global",
    onSelect: ({ openScreen }) => openScreen({ screenId: "report", params: { early } }),
  });
  return () => {};
}
