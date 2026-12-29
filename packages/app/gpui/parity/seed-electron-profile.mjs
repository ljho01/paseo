// Fills an Electron profile the way a person would: hosts, settings, shortcuts, split workspaces,
// drafts with an image, a zoom level, an allowed link type, and signed-in browser profiles. The
// copy it leaves in `electron-profile` is what a first start of the GPUI client imports, and
// `electron-profile-running` is one that was made while Electron wrote to it. It runs at the
// packaged app's origin, because the profile is keyed by it.
//
//   node packages/app/gpui/parity/seed-electron-profile.mjs
import { randomUUID } from "node:crypto";
import { cp, mkdir, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import sharp from "sharp";
import { launchElectron } from "./launch.mjs";
import { parityRoot, readState, repoRoot } from "./paths.mjs";
import { agentTab, workspaceRow } from "./scenes.mjs";

export const PROFILE_FOLDER = "electron-profile";
/** Files of unsent messages, which Electron deletes when a profile without them starts. */
export const ATTACHMENTS_FOLDER = "electron-profile-attachments";
export const LOGIN_URL = "http://localhost:18791";
const ORIGIN = "paseo://app";
const SECOND_WORKSPACE = "Second workspace";

/**
 * A page that is signed in when it has the cookie the server set, and remembers in its storage.
 * `shown` gets the text of each page that loads.
 */
export function serveLogin(shown = () => {}) {
  const server = createServer(async (request, response) => {
    const { pathname, searchParams } = new URL(request.url, LOGIN_URL);
    if (pathname === "/shown") {
      shown(Buffer.concat(await request.toArray()).toString());
      return response.end();
    }
    if (pathname === "/login") {
      const name = searchParams.get("name");
      const kept = "Max-Age=31536000; Path=/";
      response.setHeader("Set-Cookie", [
        `session=signed-in-${name}; HttpOnly; SameSite=Lax; ${kept}`,
        `theme=dark; ${kept}`,
        "until-quit=1; Path=/",
      ]);
      response.setHeader("Content-Type", "text/html; charset=utf-8");
      return response.end(
        `<script>localStorage.setItem("name", ${JSON.stringify(name)}); localStorage.setItem("한글", "값 ✓"); location.href = "/";</script>`,
      );
    }
    response.setHeader("Content-Type", "text/html; charset=utf-8");
    const session = /session=([^;]+)/.exec(request.headers.cookie ?? "")?.[1] ?? "signed out";
    return response.end(
      `<title>Account</title><h1>${session}</h1><p id="kept"></p><script>document.getElementById("kept").textContent = JSON.stringify({ ...localStorage }) + " " + document.cookie; fetch("/shown", { method: "POST", body: document.body.innerText });</script>`,
    );
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(Number(new URL(LOGIN_URL).port), "127.0.0.1", () => resolve(server));
  });
}

async function seedSecondWorkspace(state) {
  if (state.secondWorkspaceId) return state.secondWorkspaceId;
  const { WebSocket } = createRequire(path.join(repoRoot, "packages/client/package.json"))("ws");
  const { DaemonClient } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/daemon-client.js")).href
  );
  const client = new DaemonClient({
    url: `ws://${state.endpoint}/ws`,
    clientId: `parity-${randomUUID()}`,
    clientType: "cli",
    appVersion: createRequire(import.meta.url)("../../package.json").version,
    webSocketFactory: (url, options) => new WebSocket(url, { headers: options?.headers }),
  });
  await client.connect();
  try {
    const { workspace, error } = await client.createWorkspace({
      source: { kind: "directory", path: state.cwd },
      title: SECOND_WORKSPACE,
    });
    if (!workspace) throw new Error(error ?? "Workspace was not created");
    await writeFile(
      path.join(parityRoot, "state.json"),
      `${JSON.stringify({ ...state, secondWorkspaceId: workspace.id }, null, 2)}\n`,
    );
    return workspace.id;
  } finally {
    await client.close();
  }
}

/** The keys that sign this device in to its hosts, in the form the app stores. */
async function deviceKeys(serverIds) {
  const { generateDeviceKeypair, serializeDeviceKeypairJson } = await import(
    pathToFileURL(path.join(repoRoot, "packages/client/dist/index.js")).href
  );
  return serverIds.map((serverId) => [
    `@paseo:host-device-keypair-v1:${serverId}`,
    serializeDeviceKeypairJson(generateDeviceKeypair()),
  ]);
}

/** Hosts that are not reachable, settings and shortcuts, as the app stores them itself. */
function changeStorage({ relayKey, keys }) {
  for (const [key, value] of keys) localStorage.setItem(key, value);
  const change = (key, update) => {
    const value = JSON.parse(localStorage.getItem(key) ?? "null");
    localStorage.setItem(key, JSON.stringify(update(value)));
  };
  const now = new Date().toISOString();
  const host = (serverId, label, connection) => ({
    serverId,
    label,
    lifecycle: {},
    connections: [connection],
    preferredConnectionId: connection.id,
    createdAt: now,
    updatedAt: now,
  });
  change("@paseo:daemon-registry", (hosts) => [
    ...hosts,
    host("srv_seed_relay", "Build machine", {
      id: "relay:127.0.0.1:9",
      type: "relay",
      relayEndpoint: "127.0.0.1:9",
      daemonPublicKeyB64: relayKey,
    }),
    host("srv_seed_ssh", "사무실 서버", {
      id: "ssh:nobody@127.0.0.1:9",
      type: "remoteSsh",
      host: "nobody@127.0.0.1",
      sshPort: 9,
    }),
  ]);
  change("@paseo:app-settings", (settings) => ({
    ...settings,
    theme: "midnight",
    contentFontSize: 17,
    sendBehavior: "queue",
    workspaceTitleSource: "branch",
  }));
  localStorage.setItem(
    "@paseo:keyboard-shortcut-overrides",
    JSON.stringify({ "workspace-tab-new-cmd-t-mac": "Cmd+Shift+Y" }),
  );
}

async function fill({ desktop, page }, state, second) {
  const locate = (testID) =>
    page.locator(`[data-testid="${testID}"]`).filter({ visible: true }).first();
  const click = async (testID, options) => {
    await locate(testID).click({ timeout: 20_000, ...options });
    await page.waitForTimeout(700);
  };
  const newTab = async () => {
    await page.keyboard.press("Meta+Shift+y");
    await page.waitForTimeout(700);
  };
  const openPage = async (address) => {
    await page.getByPlaceholder("Enter URL").filter({ visible: true }).first().fill(address);
    await page.keyboard.press("Enter");
    await page.waitForTimeout(2_500);
  };

  await page.goto(`${ORIGIN}/`, { waitUntil: "domcontentloaded" });
  await locate(workspaceRow(state)).waitFor({ timeout: 30_000 });
  await page.waitForTimeout(3_000);
  await page.evaluate(changeStorage, {
    relayKey: Buffer.alloc(32, 7).toString("base64"),
    keys: await deviceKeys([state.serverId, "srv_seed_relay"]),
  });
  await page.reload({ waitUntil: "domcontentloaded" });

  await click(workspaceRow(state));
  await click(agentTab(state, "Two code blocks"));
  await click("workspace-split-pane-menu");
  await click("workspace-split-pane-right");
  await click("workspace-new-tab-browser");
  await openPage(`${LOGIN_URL}/login?name=default`);
  await newTab();
  await click("workspace-new-tab-browser");
  await click("browser-profile-picker");
  await click("browser-profile-create-trigger");
  await locate("browser-create-profile-input").fill("Work");
  await click("browser-create-profile-submit");
  await openPage(`${LOGIN_URL}/login?name=work`);

  // A draft with an image, in the chat of the first pane.
  await click(agentTab(state, "Two code blocks"));
  await click("message-input-root", { position: { x: 60, y: 24 } });
  await page.keyboard.insertText("보내지 않은 draft with a picture");
  const image = await sharp({
    create: { width: 320, height: 200, channels: 3, background: "#3b82f6" },
  })
    .png()
    .toBuffer();
  const transfer = await page.evaluateHandle((bytes) => {
    const data = new DataTransfer();
    const content = Uint8Array.from(atob(bytes), (character) => character.charCodeAt(0));
    data.items.add(new File([content], "blue.png", { type: "image/png" }));
    return data;
  }, image.toString("base64"));
  for (const event of ["dragenter", "dragover", "drop"]) {
    await locate("message-input-root").dispatchEvent(event, { dataTransfer: transfer });
  }
  await page.waitForTimeout(1_000);

  await click(`sidebar-workspace-row-${state.serverId}:${second}`);
  await newTab();
  await click("workspace-new-tab-terminal");
  await page.waitForTimeout(1_500);
  await click("workspace-split-pane-menu");
  await click("workspace-split-pane-down");
  await page.waitForTimeout(1_000);

  // What View > Zoom In does.
  await desktop.evaluate(({ BrowserWindow }) => {
    const { webContents } = BrowserWindow.getAllWindows()[0];
    webContents.setZoomLevel(webContents.getZoomLevel() + 0.5);
  });
  await page.waitForTimeout(3_000);
}

if (import.meta.filename === process.argv[1]) {
  const state = await readState();
  const profile = path.join(parityRoot, "electron-user-data");
  await rm(profile, { recursive: true, force: true });
  await mkdir(profile, { recursive: true });
  // The button that allows a link type is in a system dialog, so write what it writes.
  await writeFile(
    path.join(profile, "external-protocols.json"),
    `${JSON.stringify({ version: 1, allowedProtocols: ["obsidian:", "vscode:"] }, null, 2)}\n`,
  );
  const login = await serveLogin();
  const second = await seedSecondWorkspace(state);
  const electron = await launchElectron(state);
  try {
    await electron.page.waitForLoadState("load");
    await fill(electron, state, second);
    // While it runs, as a person's is when they first start the other app.
    await cp(profile, path.join(parityRoot, `${PROFILE_FOLDER}-running`), {
      recursive: true,
      filter: (source) => !path.basename(source).startsWith("Singleton"),
    });
    await electron.page.screenshot({ path: path.join(parityRoot, "electron-profile.png") });
  } catch (error) {
    await electron.page.screenshot({ path: path.join(parityRoot, "electron-profile.png") });
    throw error;
  } finally {
    await electron.close();
    login.close();
  }
  for (const [from, name] of [
    [profile, PROFILE_FOLDER],
    [path.join(state.paseoHome, "desktop-attachments"), ATTACHMENTS_FOLDER],
  ]) {
    await rm(path.join(parityRoot, name), { recursive: true, force: true });
    await cp(from, path.join(parityRoot, name), { recursive: true });
  }
}
