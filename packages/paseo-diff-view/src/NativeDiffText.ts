import type { TurboModule } from "react-native";
import { TurboModuleRegistry } from "react-native";

/**
 * Measures text with the shaper that `DiffView` paints with. Every call shapes its text as one
 * piece. `family` is a CSS font list.
 */
export interface Spec extends TurboModule {
  measure(text: string, family: string, size: number): number;
  /** The width of `text` up to each UTF-16 offset in `ends`, which is in ascending order. */
  measureEnds(text: string, ends: Array<number>, family: string, size: number): Array<number>;
}

export default TurboModuleRegistry.getEnforcing<Spec>("NativeDiffText");
