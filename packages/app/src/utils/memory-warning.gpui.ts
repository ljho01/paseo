import { AppState } from "react-native";
import type * as MemoryWarning from "./memory-warning";

// The renderer reports low memory of the system and a JavaScript heap that is close to its limit.
export const onMemoryWarning: typeof MemoryWarning.onMemoryWarning = (listener) => {
  const subscription = AppState.addEventListener("memoryWarning", listener);
  return () => subscription.remove();
};
