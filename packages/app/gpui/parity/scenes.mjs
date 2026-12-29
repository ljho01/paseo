// The screens both clients are captured on. Each file in scenes/ exports a
// function `(state) => scene[]`; add a file for a new area instead of editing one.
//
// A scene is `{ name, run(ui), leave?(ui) }`. It starts from the fixture
// workspace and drives the client through testIDs, because the two clients share
// testIDs but not URLs. `leave` closes what the scene opened.
//
// `ui` is the same for both clients: click, rightClick, hover, type(testID, text),
// press("Meta+k" | "Escape" | "ArrowDown" ...), scroll(testID, dx, dy), wait(ms),
// insert(text) into whatever has focus, dropFiles(testID, paths), has(testID).
// For content that is painted rather than made of views, click, rightClick and
// hover take a point from the element's top left as their last argument, and
// drag(testID, from, to) presses at one point and lets go at another.
// hold(testID) keeps the button down on a control and release() lets go away from it.
import { readdir } from "node:fs/promises";

export async function loadScenes(state, names = []) {
  const folder = new URL("./scenes/", import.meta.url);
  const files = (await readdir(folder)).filter((file) => file.endsWith(".mjs")).toSorted();
  const loaded = await Promise.all(files.map((file) => import(new URL(file, folder).href)));
  const scenes = loaded.flatMap((module) => module.default(state));
  const unknown = names.filter((name) => !scenes.some((scene) => scene.name === name));
  if (unknown.length) throw new Error(`Unknown scenes: ${unknown.join(", ")}`);
  return names.length ? scenes.filter((scene) => names.includes(scene.name)) : scenes;
}

/** The tab of one of the agents daemon.mjs created. */
export function agentTab(state, title) {
  const agent = state.agents.find((candidate) => candidate.title === title);
  if (!agent) throw new Error(`No fixture agent called ${title}`);
  return `workspace-tab-agent_${agent.id}`;
}

/** The scroll view around the tabs of a pane. */
export const TAB_STRIP = "workspace-tabs-scroll";

/** Whether `testID` is a tab, which can be partly or fully scrolled out of its strip. */
export const isTab = (testID) =>
  /^workspace-tab-(?!context-|menu-|switcher-|tooltip-)/.test(testID);

/** Less of a tab than this may be just its close button. */
const MIN_SHOWN_TAB = 40;

/**
 * Where a person clicks a tab: as near to its middle as its strip shows it, or null when that is
 * too little. A driver that scrolled a cut-off tab into view first would leave the strip where the
 * app does not. Both take and give window coordinates.
 */
export function shownTabPoint(tab, strip) {
  const left = Math.max(tab.x, strip.x);
  const right = Math.min(tab.x + tab.width, strip.x + strip.width);
  if (right - left < Math.min(MIN_SHOWN_TAB, tab.width)) return null;
  const middle = tab.x + tab.width / 2;
  return { x: Math.min(Math.max(middle, left + 4), right - 4), y: tab.y + tab.height / 2 };
}

/** How far to scroll a strip that hides a tab, to have the tab in its middle. */
export const toStripCenter = (tab, strip) =>
  Math.round(tab.x + tab.width / 2 - (strip.x + strip.width / 2));

/** The sidebar row that brings either client to the fixture workspace. */
export function workspaceRow(state) {
  return `sidebar-workspace-row-${state.serverId}:${state.workspaceId}`;
}

/**
 * Allows the plugins of a fixture that has some. The question covers the app, so it comes before
 * the scenes.
 */
export async function allowPlugins(ui, state) {
  if (!state.plugins) return;
  for (let quiet = 0; quiet < 15; quiet += 1) {
    if (await ui.has("plugin-execution-approval-allow")) {
      await ui.click("plugin-execution-approval-allow");
      quiet = 0;
    }
    await ui.wait(200);
  }
}

/** Leaves the picture without a hovered control. */
export const RESTING_POINTER = { x: 700, y: 799 };
