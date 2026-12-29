// The agent of voice-fixture.mjs: an ACP agent that answers every turn through Paseo's `speak` tool.
import { randomUUID } from "node:crypto";
import { Readable, Writable } from "node:stream";
import { AgentSideConnection, ndJsonStream } from "@agentclientprotocol/sdk";
import { ANSWER } from "./voice-fixture.mjs";

const sessions = new Map();

async function callSpeak(server, text, signal) {
  const response = await fetch(server.url, {
    method: "POST",
    headers: {
      ...Object.fromEntries((server.headers ?? []).map(({ name, value }) => [name, value])),
      "content-type": "application/json",
      accept: "application/json, text/event-stream",
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "tools/call",
      params: { name: "speak", arguments: { text } },
    }),
    signal,
  });
  return response.text();
}

const stream = ndJsonStream(Writable.toWeb(process.stdout), Readable.toWeb(process.stdin));
export const connection = new AgentSideConnection(
  (client) => ({
    async initialize() {
      return {
        protocolVersion: 1,
        agentCapabilities: { loadSession: true, mcpCapabilities: { http: true } },
      };
    },
    async authenticate() {
      return {};
    },
    async newSession({ mcpServers }) {
      const sessionId = randomUUID();
      sessions.set(sessionId, { mcpServers });
      return { sessionId };
    },
    async loadSession({ sessionId, mcpServers }) {
      sessions.set(sessionId, { mcpServers });
      return {};
    },
    async prompt({ sessionId }) {
      const session = sessions.get(sessionId);
      session.turn = new AbortController();
      const send = (update) => client.sessionUpdate({ sessionId, update });
      const toolCallId = randomUUID();
      const server = session.mcpServers.find(({ type }) => type === "http");
      await send({
        sessionUpdate: "tool_call",
        toolCallId,
        title: "speak",
        status: "in_progress",
        rawInput: { text: ANSWER },
      });
      try {
        const answer = server ? await callSpeak(server, ANSWER, session.turn.signal) : "no server";
        await send({
          sessionUpdate: "tool_call_update",
          toolCallId,
          status: "completed",
          rawOutput: { answer },
        });
      } catch (error) {
        await send({
          sessionUpdate: "tool_call_update",
          toolCallId,
          status: "failed",
          rawOutput: { error: String(error) },
        });
        if (session.turn.signal.aborted) return { stopReason: "cancelled" };
      }
      return { stopReason: "end_turn" };
    },
    async cancel({ sessionId }) {
      sessions.get(sessionId)?.turn?.abort();
    },
  }),
  stream,
);
