/** A diagram to draw. The same request always gives the same drawing. */
export interface DiagramRequest {
  source: string;
  colorScheme: "light" | "dark";
  thinGanttLabels: boolean;
  /** The width of the frame a browser would show the diagram in. Gantt charts are as wide. */
  frameWidth: number;
  /** C4 diagrams break their rows by the width of the screen. */
  screenWidth: number;
  pixelRatio: number;
}
