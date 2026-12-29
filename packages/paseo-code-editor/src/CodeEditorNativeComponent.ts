import { codegenNativeCommands, codegenNativeComponent } from "react-native";
import type { CodegenTypes, HostComponent, ViewProps } from "react-native";

export interface NativeProps extends ViewProps {
  /** The number of the document in `NativeCodeEditor` to show. */
  editor: CodegenTypes.Int32;
  /** A `SurfaceEvent`, as JSON. */
  onEditorEvent?: CodegenTypes.DirectEventHandler<Readonly<{ event: string }>>;
}

type CodeEditorType = HostComponent<NativeProps>;

interface NativeCommands {
  focus: (viewRef: React.ElementRef<CodeEditorType>) => void;
  blur: (viewRef: React.ElementRef<CodeEditorType>) => void;
}

export const Commands: NativeCommands = codegenNativeCommands<NativeCommands>({
  supportedCommands: ["focus", "blur"],
});

export default codegenNativeComponent<NativeProps>("PaseoCodeEditor", {
  interfaceOnly: true,
}) as CodeEditorType;
