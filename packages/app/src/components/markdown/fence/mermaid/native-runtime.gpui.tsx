import { useCallback, useEffect, useRef, useState } from "react";
import { Dimensions, PixelRatio, type ViewStyle } from "react-native";
import {
  MermaidView,
  NativeMermaid,
  type DiagramRequest,
} from "../../../../../../paseo-mermaid/src";
import type { DiagramColorScheme, DiagramDimensions, MermaidRenderRequest } from "./render-model";
import { MermaidRuntimeRequestDriver } from "./runtime/request-driver";

export interface MermaidRenderedMessage extends DiagramDimensions {
  revision: number;
  source: string;
  colorScheme: DiagramColorScheme;
}

interface MermaidNativeRuntimeProps {
  /** The diagram to show until there is another one, if it has been drawn before. */
  initial: { source: string; colorScheme: DiagramColorScheme } | null;
  request: MermaidRenderRequest | null;
  frameWidth: number;
  onRendered: (message: MermaidRenderedMessage) => void;
  onRenderFailed: (revision: number) => void;
}

/** What `MermaidView` was last given for a diagram. */
const drawnDiagrams = new Map<string, string>();
const DRAWN_LIMIT = 50;

function drawnKey(source: string, colorScheme: DiagramColorScheme): string {
  return `${colorScheme}\u0000${source}`;
}

function rememberDrawn(key: string, diagram: string): void {
  drawnDiagrams.delete(key);
  const oldest = drawnDiagrams.keys().next().value;
  if (oldest !== undefined && drawnDiagrams.size >= DRAWN_LIMIT) drawnDiagrams.delete(oldest);
  drawnDiagrams.set(key, diagram);
}

export function wasDiagramDrawn(source: string, colorScheme: DiagramColorScheme): boolean {
  return drawnDiagrams.has(drawnKey(source, colorScheme));
}

function describeDiagram(request: MermaidRenderRequest, frameWidth: number): string {
  return JSON.stringify({
    source: request.source,
    colorScheme: request.colorScheme,
    thinGanttLabels: true,
    frameWidth: Math.round(frameWidth),
    screenWidth: Dimensions.get("screen").width,
    pixelRatio: PixelRatio.get(),
  } satisfies DiagramRequest);
}

async function drawDiagram(diagram: string): Promise<DiagramDimensions | null> {
  try {
    return await NativeMermaid.render(diagram);
  } catch {
    return null;
  }
}

/** Draws with Mermaid on a thread of its own. Sizing and gestures belong to the viewport around. */
export function MermaidNativeRuntime({
  initial,
  request,
  frameWidth,
  onRendered,
  onRenderFailed,
}: MermaidNativeRuntimeProps) {
  const driverRef = useRef<MermaidRuntimeRequestDriver | null>(null);
  const isMountedRef = useRef(false);
  const [diagram, setDiagram] = useState<string | null>(
    () => (initial && drawnDiagrams.get(drawnKey(initial.source, initial.colorScheme))) ?? null,
  );

  const drawFrom = useCallback(
    async (first: MermaidRenderRequest | null) => {
      let current = first;
      while (current) {
        const { revision, source, colorScheme } = current;
        const next = describeDiagram(current, frameWidth);
        const size = await drawDiagram(next);
        if (!isMountedRef.current) return;
        if (size) {
          rememberDrawn(drawnKey(source, colorScheme), next);
          setDiagram(next);
          onRendered({ revision, source, colorScheme, width: size.width, height: size.height });
        } else {
          onRenderFailed(revision);
        }
        current = driverRef.current?.settled(revision, size !== null) ?? null;
      }
    },
    [frameWidth, onRenderFailed, onRendered],
  );

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!driverRef.current) {
      driverRef.current = new MermaidRuntimeRequestDriver();
      driverRef.current.ready();
    }
    void drawFrom(driverRef.current.update(request));
  }, [drawFrom, request]);

  return diagram === null ? null : <MermaidView diagram={diagram} style={viewStyle} />;
}

const viewStyle: ViewStyle = { width: "100%", height: "100%" };
