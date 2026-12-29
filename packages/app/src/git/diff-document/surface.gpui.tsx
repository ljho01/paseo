import type { ComponentType } from "react";
import { useWorkspaceScreenModel } from "@/workspace/context";
// The package is not an npm workspace; the GPUI host autolinks it by path.
import { DiffView, NativeDiffText, type DiffViewProps } from "../../../../paseo-diff-view/src";
import { GpuiDiffSurface, type NativeDiff } from "./gpui/surface";
import type { DiffSurfaceProps } from "./types";

const native: NativeDiff = {
  View: DiffView as ComponentType<DiffViewProps>,
  text: {
    measure: (text, family, size) => NativeDiffText.measure(text, family, size),
    measureEnds: (text, ends, family, size) => NativeDiffText.measureEnds(text, ends, family, size),
  },
};

export function DiffSurface(props: DiffSurfaceProps) {
  const { diffDocuments } = useWorkspaceScreenModel();
  return <GpuiDiffSurface {...props} native={native} cache={diffDocuments} />;
}
