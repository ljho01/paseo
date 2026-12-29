import { codegenNativeComponent } from "react-native";
import type { HostComponent, ViewProps } from "react-native";

export interface NativeProps extends ViewProps {
  /** What was given to `NativeMermaid.render`. The view fills its box with the diagram. */
  diagram: string;
}

export default codegenNativeComponent<NativeProps>("PaseoMermaidView", {
  interfaceOnly: true,
}) as HostComponent<NativeProps>;
