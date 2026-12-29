// Records what the Electron app copies for selections in the Markdown fixture. The
// Markdown engine keeps the result as a test, copy_table.json, and has to copy the
// same. It needs a daemon started with --markdown.
//
//   node packages/app/gpui/parity/copied-markdown.mjs <file>
import { writeFile } from "node:fs/promises";
import { launchElectron } from "./launch.mjs";
import { readState } from "./paths.mjs";

const [file] = process.argv.slice(2);
if (!file) throw new Error("Name the file to write");

/**
 * Selections by the text they start and end in, with the offset in it. A number
 * after the text picks a later one of the same text.
 */
const SELECTIONS = {
  "Markdown text": [
    [
      ["Heading one", 0],
      ["After the rule.", 15],
    ],
    [
      ["Heading one", 0],
      ["Heading one", 11],
    ],
    [
      ["Heading one", 4],
      ["Plain text with ", 5],
    ],
    [
      ["Plain text with ", 6],
      [" and ", 5],
    ],
    [
      ["strong", 0],
      ["strong", 6],
    ],
    [
      ["strong", 2],
      ["emphasis", 8],
    ],
    [
      ["strong", 0],
      ["emphasis", 3],
    ],
    [
      ["both", 0],
      ["struck out", 10],
    ],
    [
      ["inline code", 0],
      ["inline code", 11],
    ],
    [
      ["inline code", 3],
      ["strong code", 11],
    ],
    [
      ["Plain text with ", 0],
      ["inline code", 6],
    ],
    [
      ["a link", 0],
      ["a link", 6],
    ],
    [
      ["strong code", 0],
      ["a link", 6],
    ],
    [
      ["a link", 2],
      ["A hard soft break", 6],
    ],
    [
      ["Plain text with ", 0],
      ["A hard soft break", 17],
    ],
    [
      ["A hard soft break", 0],
      ["Heading two with ", 7],
    ],
    [
      ["linked code", 0],
      [" on the same line", 5],
    ],
    [
      ["한국어와 ", 2],
      ["링크", 2],
    ],
    [
      ["Bare ", 0],
      ["After the rule.", 5],
    ],
  ],
  "Markdown code": [
    [
      ["Highlighted code:", 0],
      ["Last line.", 10],
    ],
    [
      ["Highlighted code:", 12],
      ["export", 6],
    ],
    [
      ["export", 0],
      ["parse", 5],
    ],
    [
      ["const", 0],
      ["Last line.", 4],
    ],
    [
      ["Highlighted code:", 17],
      ["import", 6],
    ],
    [
      ["no language, just text", 3],
      ["  indented 한글 텍스트", 10],
    ],
  ],
  "Markdown lists": [
    [
      ["First bullet", 0],
      ["Nested finished task", 20],
    ],
    [
      ["First bullet", 0],
      ["First bullet", 12],
    ],
    [
      ["First bullet", 6],
      ["Last bullet", 11],
    ],
    [
      ["First bullet", 6],
      ["Last bullet", 4],
    ],
    [
      ["Second bullet with ", 0],
      ["Third level", 11],
    ],
    [
      ["Nested bullet", 0],
      ["Nested again", 12],
    ],
    [
      ["Nested again", 3],
      ["First step", 10],
    ],
    [
      ["First step", 0],
      ["Third step", 10],
    ],
    [
      ["Second step", 0],
      ["A paragraph inside the second step.", 11],
    ],
    [
      ["Inner step", 0],
      ["Third step", 5],
    ],
    [
      ["Third step", 0],
      ["Ten", 3],
    ],
    [
      ["Ten", 0],
      ["할 일 항목", 5],
    ],
    [
      ["Open task", 0],
      ["Nested finished task", 20],
    ],
  ],
  "Markdown quotes": [
    [
      ["A quote with ", 0],
      ["Careful.", 8],
    ],
    [
      ["A quote with ", 0],
      ["Second paragraph of the quote", 16],
    ],
    [
      ["strong", 0],
      ["Outer", 5],
    ],
    [
      ["Outer", 0],
      ["A list in a quote", 17],
    ],
    [
      ["Outer", 2],
      ["Inner quote", 11],
    ],
    [
      ["Inner quote", 0],
      ["A note with a ", 6],
    ],
    [
      ["A tip.", 0],
      ["Something important.", 20],
    ],
  ],
  "Markdown tables": [
    [
      ["Name", 0],
      ["An image in a cell", 18],
    ],
    [
      ["Name", 0],
      ["7", 1],
    ],
    [
      ["Kind", 0],
      ["number", 6],
    ],
    [
      ["alpha", 0],
      ["23,456", 6],
    ],
    [
      ["beta", 1],
      ["감마", 1],
    ],
    [
      ["alpha", 0],
      ["alpha", 5],
    ],
    [
      ["7", 0],
      ["Option", 6],
    ],
    [
      ["Option", 0],
      ["Default", 7],
    ],
    [
      ["Picture", 0],
      ["An image in a cell", 8],
    ],
    [
      ["Name", 4],
      ["alpha", 3],
    ],
    [
      ["Kind", 2],
      ["alpha", 0],
    ],
  ],
  "Markdown images": [
    [
      ["Inline ", 0],
      [" wide picture in a line.", 24],
    ],
    [
      ["Inline ", 3],
      [" badge and ", 6],
    ],
  ],
  "Markdown video": [
    [
      ["A video:", 0],
      ["A missing picture:", 18],
    ],
  ],
  "Markdown math": [
    [
      ["Inline ", 0],
      ["A broken formula ", 17],
    ],
    [
      [", a fraction ", 2],
      [" sit on the line. ", 4],
    ],
  ],
  "Markdown diagrams": [
    [
      ["First step", 0],
      ["Third step", 10],
    ],
    [
      ["Second step with a diagram", 0],
      ["Text after the diagram, in the item.", 36],
    ],
    [
      ["Quote before", 0],
      ["Quote after", 11],
    ],
    [
      ["Between ", 0],
      ["Last line.", 10],
    ],
    [
      ["Quote before", 6],
      ["Last line.", 4],
    ],
  ],
};

/** Runs in the page: selects from one text to another and copies, without the clipboard. */
function copyBetween([from, to]) {
  const chat = [...document.querySelectorAll('[data-testid="agent-chat-scroll"]')].find(
    (element) => element.checkVisibility() && element.offsetWidth > 0,
  );
  const messages = [...chat.querySelectorAll('[data-testid="assistant-message"]')];
  const find = ([text, offset, nth = 0], after) => {
    let left = nth;
    for (const message of messages) {
      const texts = document.createTreeWalker(message, NodeFilter.SHOW_TEXT);
      while (texts.nextNode()) {
        const node = texts.currentNode;
        const at = node.data.indexOf(text);
        if (at < 0 || node.parentElement.closest(".katex-mathml, button, style")) continue;
        const isBefore =
          after && after.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_PRECEDING;
        if (isBefore || left-- > 0) continue;
        return [node, at + offset];
      }
    }
    throw new Error(`No text "${text}"`);
  };
  const start = find(from);
  const end = find(to, start[0]);
  const selection = getSelection();
  selection.setBaseAndExtent(...start, ...end);
  const clipboardData = new DataTransfer();
  start[0].parentElement.dispatchEvent(
    new ClipboardEvent("copy", { clipboardData, bubbles: true, cancelable: true }),
  );
  const visible = selection.toString();
  selection.removeAllRanges();
  return {
    from,
    to,
    visible,
    plain: clipboardData.getData("text/plain"),
    html: clipboardData.getData("text/html"),
  };
}

/**
 * Runs in the page: the parsed Markdown behind the messages of the chat, in order,
 * with the images named as the messages name them.
 */
function parsedMessages() {
  const chat = [...document.querySelectorAll('[data-testid="agent-chat-scroll"]')].find(
    (element) => element.checkVisibility() && element.offsetWidth > 0,
  );
  const sources = {};
  for (const element of chat.querySelectorAll("[data-paseo-markdown-image-sources]")) {
    Object.assign(sources, JSON.parse(element.dataset.paseoMarkdownImageSources));
  }
  // The native parser gives every attribute as a string.
  const written = ([name, value]) => [
    name,
    String(name === "url" ? (sources[value] ?? value) : value),
  ];
  const slim = ({ type, content, attributes, children }) => ({
    type,
    content,
    attributes: attributes && Object.fromEntries(Object.entries(attributes).map(written)),
    children: children?.map(slim),
  });
  // The component that shows a message memoizes what it parsed.
  const parsedIn = (fiber) => {
    const found = [];
    for (let hook = fiber.memoizedState; hook?.next; hook = hook.next) {
      const ast = hook.memoizedState?.[0]?.ast;
      if (ast?.type === "Document") found.push(ast);
    }
    return found;
  };
  const parsedAround = (element) => {
    const key = Object.keys(element).find((name) => name.startsWith("__reactFiber$"));
    const found = [];
    for (let fiber = element[key]; fiber && found.length === 0; fiber = fiber.return) {
      found.push(...parsedIn(fiber));
    }
    return found;
  };
  const parts = chat.querySelectorAll('[data-testid="assistant-message"] *');
  return [...new Set([...parts].flatMap(parsedAround))].map(slim);
}

const state = await readState();
const { page, close } = await launchElectron(state);
try {
  await page.waitForLoadState("load");
  const shown = (id) => page.locator(`[data-testid="${id}"]`).filter({ visible: true }).first();
  await shown(`sidebar-workspace-row-${state.serverId}:${state.workspaceId}`).click();
  const table = [];
  for (const [title, selections] of Object.entries(SELECTIONS)) {
    const agent = state.agents.find((one) => one.title === title);
    await shown(`workspace-tab-agent_${agent.id}`).click();
    await shown("assistant-message").waitFor();
    await page.waitForTimeout(1500);
    const messages = await page.evaluate(parsedMessages);
    const copies = [];
    for (const selection of selections) {
      copies.push(await page.evaluate(copyBetween, selection));
    }
    table.push({ title, messages, copies });
  }
  // The pictures themselves say nothing about the copy.
  const lines = table.map((chat) =>
    JSON.stringify(chat).replaceAll(/data:image\/[^,"]*,[^")\\]*/g, "data:image/png;base64,AA=="),
  );
  await writeFile(file, `[\n${lines.join(",\n")}\n]\n`);
} finally {
  await close();
}
