import type { RefObject } from "react";
import type { View } from "react-native";
import type { KeyboardFocusSurface } from "./focus-surfaces";

/** The web reads the focused control's surroundings off the DOM, and touch platforms focus only inputs. */
export function useKeyboardFocusSurfaceWithin(
  _surface: KeyboardFocusSurface,
  _ref: RefObject<View | null>,
): void {}
