import type { DiagramRequest } from "../../../../../../../paseo-mermaid/src/request";
import { advanceTimers } from "./isolate-globals";
import { setTextHost } from "./dom/fonts";
import { setPageSize } from "./dom/geometry";
import { createHtmlDocument } from "./dom/nodes";
import { installWindow } from "./dom/window";
import { drawDiagram, viewOf, type DrawingLayer } from "./isolate-drawing";
import { parseMermaidRuntimeMessage } from "./messages";

/** What the host gets. */
export type DiagramAnswer =
  | {
      width: number;
      height: number;
      /** What the host fits into a frame of another size: x, y, width and height. */
      view: [x: number, y: number, width: number, height: number];
      layers: DrawingLayer[];
    }
  | { failed: true };

declare global {
  /** The ascent, the descent and the x-height, then the offsets of `TextMeasure`. */
  var hostMeasureText: (
    text: string,
    families: string,
    size: number,
    weight: number,
    italic: boolean,
  ) => number[];
  /** Takes what `hostMeasureText` takes, and the two ends of a band below the baseline. */
  var hostInkBetween: (
    text: string,
    families: string,
    size: number,
    weight: number,
    italic: boolean,
    top: number,
    bottom: number,
  ) => number[];
  var hostLineBreaks: (text: string) => number[];
  var hostPost: (answer: string) => void;
  /** The page of `build-runtime.mjs`, which this one has to lay out alike. */
  var PAGE_STYLE: string;
  var PAGE_BODY: string;
}

const FRAME_HEIGHT = 240;

/** Some diagrams are drawn after their id, which has the revision in it. A browser starts at 1. */
const REVISION = 1;

const page = createHtmlDocument();

function measureText(...text: Parameters<typeof hostMeasureText>) {
  const [ascent, descent, xHeight, ...offsets] = hostMeasureText(...text);
  return { ascent, descent, xHeight, offsets };
}

function answer(value: DiagramAnswer): void {
  hostPost(JSON.stringify(value));
}

function receive(data: string): void {
  const message = parseMermaidRuntimeMessage(JSON.parse(data));
  if (message?.type === "renderError") answer({ failed: true });
  if (message?.type !== "rendered") return;
  const { width, height } = message;
  // The host makes the frame as large as the diagram, and the diagram fills the frame.
  setPageSize(width, height);
  const diagram = page.querySelector("#diagram");
  const svg = diagram?.querySelector("svg");
  if (svg) {
    answer({ width, height, view: viewOf(svg), layers: drawDiagram(svg, width, height) });
  } else answer({ failed: true });
  if (diagram) diagram.innerHTML = "";
}

function renderDiagram(json: string): void {
  const request: DiagramRequest = JSON.parse(json);
  const { source, colorScheme, thinGanttLabels, pixelRatio } = request;
  setTextHost({
    pixelRatio,
    measureText,
    inkBetween: hostInkBetween,
    lineBreaks: hostLineBreaks,
  });
  setPageSize(request.frameWidth, FRAME_HEIGHT);
  Object.assign(globalThis, {
    devicePixelRatio: pixelRatio,
    screen: { availWidth: request.screenWidth },
  });
  window.__PASEO_MERMAID_RUNTIME_RECEIVE__?.({
    type: "render",
    revision: REVISION,
    source,
    colorScheme,
    interactive: false,
    thinGanttLabels,
  });
}

installWindow(page);
page.head!.innerHTML = `<style>${PAGE_STYLE}</style>`;
page.body!.innerHTML = PAGE_BODY;

Object.assign(globalThis, {
  ReactNativeWebView: { postMessage: receive },
  advanceTimers,
  renderDiagram,
});
