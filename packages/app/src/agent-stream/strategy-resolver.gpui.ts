import type { ResolveStreamRenderStrategyInput, StreamStrategy } from "./strategy";
import { createGpuiStreamStrategy } from "./strategy-gpui";

export function resolveStreamRenderStrategy(
  input: ResolveStreamRenderStrategyInput,
): StreamStrategy {
  return createGpuiStreamStrategy({ isMobileBreakpoint: input.isMobileBreakpoint });
}
