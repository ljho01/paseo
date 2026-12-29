import { codegenNativeComponent } from "react-native";
import type { CodegenTypes, HostComponent, ViewProps } from "react-native";

export interface NativeProps extends ViewProps {
  /** The lines to paint: a `DiffDrawing` as JSON. */
  drawing: string;
  /**
   * The rectangles behind selected text, each a line high. `x` is before the file scrolls sideways,
   * and what then lies outside `left` and `right` is not painted.
   */
  selection?: ReadonlyArray<
    Readonly<{
      file: CodegenTypes.Int32;
      x: CodegenTypes.Float;
      y: CodegenTypes.Float;
      width: CodegenTypes.Float;
      left: CodegenTypes.Float;
      right: CodegenTypes.Float;
    }>
  >;
  /** Whether there is selected text to copy or give up. */
  hasSelection?: boolean;
  /** The index of the file whose header is painted as hovered, or -1. */
  activeFile?: CodegenTypes.WithDefault<CodegenTypes.Int32, -1>;
  /** A mouse button went down at a point of the document. */
  onDiffPress?: CodegenTypes.DirectEventHandler<
    Readonly<{
      x: CodegenTypes.Float;
      y: CodegenTypes.Float;
      /** As `MouseEvent.button` has it. */
      button: CodegenTypes.Int32;
      clickCount: CodegenTypes.Int32;
      ctrlKey: boolean;
    }>
  >;
  /** The code of a file scrolled sideways. */
  onDiffScroll?: CodegenTypes.DirectEventHandler<
    Readonly<{ path: string; offset: CodegenTypes.Float }>
  >;
  /** `copy`, `selectAll` or `clearSelection`: a key or Edit menu command the focused view took. */
  onDiffCommand?: CodegenTypes.DirectEventHandler<Readonly<{ command: string }>>;
}

export default codegenNativeComponent<NativeProps>("PaseoDiffView", {
  interfaceOnly: true,
}) as HostComponent<NativeProps>;
