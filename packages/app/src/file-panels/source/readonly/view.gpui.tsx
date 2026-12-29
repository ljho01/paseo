import { type ComponentProps, useMemo } from "react";
import { FileSourceView as SourceView } from "./view.web";

/** On the web only an editor to write in has the font for code. */
export function FileSourceView({ theme, ...props }: ComponentProps<typeof SourceView>) {
  const readonlyTheme = useMemo(() => ({ ...theme, monoFont: theme.uiFont }), [theme]);
  return <SourceView {...props} theme={readonlyTheme} />;
}
