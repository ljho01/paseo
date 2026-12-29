import { createContext } from "react";
import type { View, ViewProps } from "react-native";

/** Tells the panel about a row that keys can move to. Returns the call that takes it back out. */
export type RegisterNewTabRow = (row: View) => () => void;

export const NewTabRowContext = createContext<RegisterNewTabRow | null>(null);

export interface NewTabRowFocusInput {
  active: boolean;
  focusPane: () => void;
}

export interface NewTabRowFocus {
  containerProps: ViewProps;
  registerRow: RegisterNewTabRow | null;
}
