import type { CodegenTypes, TurboModule } from "react-native";
import { TurboModuleRegistry } from "react-native";

/**
 * The document that a `PaseoCodeEditor` view shows. Offsets count UTF-16 units.
 * Places are in pixels from the view's top left corner, and heights from the top of
 * the first line, scrolled or not.
 *
 * Every method returns something, because only those run at once and in order. A
 * question about where things are has an empty answer until the view has a size.
 */
export interface Spec extends TurboModule {
  /** Has the view with this number show `text`, whether or not it has mounted yet. */
  open(id: CodegenTypes.Int32, text: string, update: string): boolean;
  close(id: CodegenTypes.Int32): boolean;
  /** Applies a `SurfaceUpdate`, as JSON. The view is not painted while `more` follow. */
  update(id: CodegenTypes.Int32, update: string, more: boolean): boolean;
  /** The numbers of a `Geometry`, in order. */
  geometry(id: CodegenTypes.Int32): Array<number>;
  /** Returns whether that moved anything. */
  scrollTo(id: CodegenTypes.Int32, left: number, top: number): boolean;
  /** Takes a moment for it, as a browser does after a key that scrolls. */
  scrollBy(id: CodegenTypes.Int32, left: number, top: number): boolean;
  /** Left, top, right and bottom of the text at an offset. */
  coordsAt(id: CodegenTypes.Int32, at: number, side: CodegenTypes.Int32): Array<number>;
  /** The offset closest to a point, and which side of it the point is on. */
  offsetAt(id: CodegenTypes.Int32, x: number, y: number): Array<number>;
  /** The heights that the line at an offset starts and ends at. */
  lineBox(id: CodegenTypes.Int32, at: number): Array<number>;
  /** The offset where the line at a height starts. */
  lineAtHeight(id: CodegenTypes.Int32, height: number): number;
}

export default TurboModuleRegistry.getEnforcing<Spec>("NativeCodeEditor");
