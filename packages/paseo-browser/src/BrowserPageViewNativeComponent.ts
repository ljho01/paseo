import { codegenNativeComponent, type ViewProps } from "react-native";

/**
 * Shows the page with this id. The page belongs to `NativePaseoBrowser`: it
 * keeps running when the view unmounts or is hidden, and moves to the view that
 * mounted last when two show it.
 */
export interface NativeProps extends ViewProps {
  browserId: string;
}

export default codegenNativeComponent<NativeProps>("PaseoBrowserPageView", {
  interfaceOnly: true,
});
