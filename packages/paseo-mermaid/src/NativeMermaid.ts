import type { TurboModule } from "react-native";
import { TurboModuleRegistry } from "react-native";

export interface DiagramSize {
  width: number;
  height: number;
}

/** Draws diagrams on a thread of its own, one after the other. */
export interface Spec extends TurboModule {
  /**
   * Draws a diagram for a `MermaidView` to show, which is given the same `diagram`: a
   * `DiagramRequest` as JSON. Rejects when Mermaid cannot draw the source.
   */
  render(diagram: string): Promise<DiagramSize>;
}

export default TurboModuleRegistry.getEnforcing<Spec>("NativeMermaid");
