// Gives browser commands to a client as an agent of the parity daemon does.
import { readFile } from "node:fs/promises";
import path from "node:path";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StreamableHTTPClientTransport } from "@modelcontextprotocol/sdk/client/streamableHttp.js";
import { Agent } from "undici";

export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function daemonLock(state) {
  return JSON.parse(await readFile(path.join(state.paseoHome, "paseo.pid"), "utf8"));
}

async function connectTools(state, callerAgentId) {
  const url = new URL(`http://${state.endpoint}/_internal/mcp/agents`);
  if (callerAgentId) url.searchParams.set("callerAgentId", callerAgentId);
  // The daemon takes the owner's calls over its private socket only.
  const dispatcher = new Agent({ socketPath: (await daemonLock(state)).ownerEndpoint });
  const mcp = new Client({ name: "parity", version: "1.0.0" });
  await mcp.connect(new StreamableHTTPClientTransport(url, { requestInit: { dispatcher } }));
  return mcp;
}

/** The tools act for an agent that runs, in its workspace. */
async function startCaller(state) {
  const mcp = await connectTools(state);
  const response = await mcp.callTool({
    name: "create_agent",
    arguments: {
      relationship: { kind: "detached" },
      workspace: { kind: "existing", workspaceId: state.workspaceId },
      title: "Browser automation",
      provider: "mock/e2e-fast-stream",
      settings: { modeId: "load-test" },
      initialPrompt: "Hello",
    },
  });
  await mcp.close();
  const agentId = response.structuredContent?.agentId;
  if (!agentId) throw new Error(`No caller: ${JSON.stringify(response)}`);
  return agentId;
}

/** Resolves once a client answers. `onImage` gets each picture and returns what stands for it. */
export async function openBrowserTools(state, onImage = () => "<image>") {
  const mcp = await connectTools(state, await startCaller(state));
  const call = async (name, args = {}) => {
    const response = await mcp.callTool({ name: `browser_${name}`, arguments: args });
    const payload = response.structuredContent ?? { content: response.content };
    const image = response.content?.find((part) => part.type === "image");
    if (image) {
      const instead = await onImage(Buffer.from(image.data, "base64"));
      if (payload.result?.dataBase64) payload.result.dataBase64 = instead;
    }
    return payload;
  };
  for (let attempt = 0; ; attempt++) {
    const answer = await call("list_tabs");
    if (answer.ok) return { call, close: () => mcp.close() };
    if (attempt === 60) throw new Error(`No browser host: ${JSON.stringify(answer)}`);
    await wait(500);
  }
}
