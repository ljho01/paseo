import { createElement, useEffect, useState } from "react";
import { AccessibilityInfo } from "react-native";
import { ReducedMotionConfig, ReduceMotion } from "react-native-reanimated";

/** Reanimated reads the system's Reduce Motion once, at launch. This gives it every later change. */
export function ReducedMotionSync() {
  const [changedTo, setChangedTo] = useState(null);
  useEffect(() => {
    const subscription = AccessibilityInfo.addEventListener("reduceMotionChanged", setChangedTo);
    return () => subscription.remove();
  }, []);
  if (changedTo === null) return null;
  return createElement(ReducedMotionConfig, {
    mode: changedTo ? ReduceMotion.Always : ReduceMotion.Never,
  });
}
