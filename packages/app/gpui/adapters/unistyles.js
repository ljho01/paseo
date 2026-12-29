import React, { createContext, forwardRef, use, useSyncExternalStore } from "react";
import { jsx } from "react/jsx-runtime";
import * as Native from "react-native";

// GPUI has Fabric but no Nitro/Unistyles shadow-tree bindings. StyleSheet.create
// caches resolved styles per (themeName, themeVersion, breakpoint), Dimensions
// emits only on breakpoint transitions, and <UnistylesProvider> drives updates
// through React Context so mounted primitives register 0 module listeners.
const RESOLVE_STYLE = Symbol("paseo.gpui.resolveStyle");
const SHEET_DEPS = Symbol("paseo.gpui.sheetDeps");
const UNSET = Symbol("paseo.gpui.unset");
const MAX_DYNAMIC_STYLE_CACHE = 64;

const themeListeners = new Set();
const breakpointListeners = new Set();
const ThemeRevisionContext = createContext(null);
const BreakpointRevisionContext = createContext(null);
// The interface font the user chose, for text that names no family. `null` while it is the
// one the themes were configured with, which the renderer draws unnamed text in anyway.
export const InterfaceFontContext = createContext(null);

let themes = {};
const themeVersions = Object.create(null);
let themeName = "dark";
let adaptive = true;
let breakpoints = {};
let sortedBreakpoints = [];
let activeBreakpoint;
let currentColorScheme = Native.Appearance.getColorScheme() ?? "light";
let configured = false;
let configuredInterfaceFont;
let themeRevision = 0;
let breakpointRevision = 0;

function resolveBreakpoint(width) {
  for (let i = sortedBreakpoints.length - 1; i >= 0; i -= 1) {
    if (sortedBreakpoints[i][1] <= width) return sortedBreakpoints[i][0];
  }
  return undefined;
}

const emitTheme = () => {
  themeRevision += 1;
  for (const listener of themeListeners) listener();
};
const emitBreakpoint = () => {
  breakpointRevision += 1;
  for (const listener of breakpointListeners) listener();
};
const subscribeSet = (set) => (listener) => (set.add(listener), () => set.delete(listener));
const subscribeTheme = subscribeSet(themeListeners);
const subscribeBreakpoint = subscribeSet(breakpointListeners);
const subscribeAll = (listener) => {
  themeListeners.add(listener);
  breakpointListeners.add(listener);
  return () => {
    themeListeners.delete(listener);
    breakpointListeners.delete(listener);
  };
};
const getThemeSnapshot = () => themeRevision;
const getBreakpointSnapshot = () => breakpointRevision;
const getAllSnapshot = () => themeRevision + breakpointRevision * 1048576;

const theme = () => themes[themeName];
const runtime = (tracker) => ({
  get themeName() {
    return themeName;
  },
  get colorScheme() {
    return currentColorScheme;
  },
  get screen() {
    if (tracker) tracker.usesBreakpoint = true;
    return Native.Dimensions.get("window");
  },
  insets: { top: 0, bottom: 0, left: 0, right: 0, ime: 0 },
  pixelRatio: Native.PixelRatio.get(),
  fontScale: Native.PixelRatio.getFontScale(),
  get breakpoint() {
    if (tracker) tracker.usesBreakpoint = true;
    return activeBreakpoint;
  },
});

Native.Dimensions.addEventListener("change", ({ window }) => {
  if (!configured) return;
  const next = resolveBreakpoint(window?.width ?? Native.Dimensions.get("window").width);
  if (next !== activeBreakpoint) {
    activeBreakpoint = next;
    emitBreakpoint();
  }
});

Native.Appearance.addChangeListener(({ colorScheme }) => {
  const nextScheme = colorScheme ?? "light";
  const schemeChanged = nextScheme !== currentColorScheme;
  currentColorScheme = nextScheme;
  let themeChanged = false;
  if (adaptive && themes[nextScheme] && themeName !== nextScheme) {
    themeName = nextScheme;
    themeChanged = true;
  }
  if (themeChanged || schemeChanged) emitTheme();
});

function resolveResponsive(value, width, depState) {
  if (Array.isArray(value)) {
    let next = null;
    for (let i = 0; i < value.length; i += 1) {
      const resolved = resolveResponsive(value[i], width, depState);
      if (resolved !== value[i]) (next ??= value.slice())[i] = resolved;
    }
    return next ?? value;
  }
  if (!value || typeof value !== "object" || Object.getPrototypeOf(value) !== Object.prototype) {
    return value;
  }
  const keys = Object.keys(value);
  if (keys.length > 0 && keys.every((k) => k in breakpoints)) {
    if (depState) depState.usesBreakpoint = true;
    let bestKey;
    let bestMin = -Infinity;
    for (const key of keys) {
      const min = breakpoints[key];
      if (min <= width && min >= bestMin) {
        bestMin = min;
        bestKey = key;
      }
    }
    return bestKey === undefined ? undefined : resolveResponsive(value[bestKey], width, depState);
  }
  let next = null;
  for (const key of keys) {
    const resolved = resolveResponsive(value[key], width, depState);
    if (resolved !== value[key]) (next ??= { ...value })[key] = resolved;
  }
  return next ?? value;
}

const SHADOW_KEYS = new Set(["shadowColor", "shadowOffset", "shadowOpacity", "shadowRadius"]);

function shadowColor(color, opacity) {
  if (opacity === 1) return color;
  const argb = Native.processColor(color) >>> 0;
  const channel = (shift) => (argb >>> shift) & 0xff;
  return `rgba(${channel(16)}, ${channel(8)}, ${channel(0)}, ${(channel(24) / 255) * opacity})`;
}

// Unistyles on web draws `shadow*` as one CSS box shadow, whose opacity is 1 when the style
// names none; React Native's own default is 0, so the renderer cannot fill it in.
function withBoxShadow(style) {
  if (!style || typeof style !== "object") return style;
  const keys = Object.keys(style);
  if (!keys.some((key) => SHADOW_KEYS.has(key))) return style;
  const next = {};
  for (const key of keys) {
    if (!SHADOW_KEYS.has(key)) {
      next[key] = style[key];
      continue;
    }
    next.boxShadow = [
      {
        offsetX: style.shadowOffset?.width ?? 0,
        offsetY: style.shadowOffset?.height ?? 0,
        blurRadius: style.shadowRadius ?? 0,
        color: shadowColor(style.shadowColor ?? "#000000", style.shadowOpacity ?? 1),
      },
    ];
  }
  return next;
}

const resolveStyleValue = (style, width, depState) =>
  withBoxShadow(resolveResponsive(style, width, depState));

function tagResolvedStyle(styleObj, resolveLatest, sheetDeps) {
  if (!styleObj || typeof styleObj !== "object" || Array.isArray(styleObj)) return styleObj;
  if (Object.prototype.hasOwnProperty.call(styleObj, RESOLVE_STYLE)) return styleObj;
  const target = Object.isExtensible(styleObj) ? styleObj : { ...styleObj };
  Object.defineProperty(target, RESOLVE_STYLE, { value: resolveLatest });
  Object.defineProperty(target, SHEET_DEPS, { value: sheetDeps });
  return target;
}

function cacheKeyForArgs(args) {
  if (args.length === 0) return "__0";
  if (args.length > 2) return null;
  for (const arg of args) {
    const t = typeof arg;
    if (arg !== null && t !== "string" && t !== "number" && t !== "boolean" && t !== "undefined") {
      return null;
    }
  }
  return args.length === 1
    ? `${typeof args[0]}:${String(args[0])}`
    : `${typeof args[0]}:${String(args[0])}\u0000${typeof args[1]}:${String(args[1])}`;
}

function wrapDynamicStyleFn(fn, width, depState, resolveKeyFn, sheetDeps) {
  const callCache = new Map();
  return (...args) => {
    const key = cacheKeyForArgs(args);
    if (key !== null && callCache.has(key)) return callCache.get(key);
    const resolved = tagResolvedStyle(
      resolveStyleValue(fn(...args), width, depState),
      () => resolveKeyFn()(...args),
      sheetDeps,
    );
    if (key !== null && callCache.size < MAX_DYNAMIC_STYLE_CACHE) callCache.set(key, resolved);
    return resolved;
  };
}

function inspectStyle(value, flags) {
  if (!value) return false;
  if (typeof value === "function") return (flags.theme = flags.breakpoint = true);
  if (typeof value !== "object") return false;
  const deps = value[SHEET_DEPS];
  if (deps) {
    if (deps.theme) flags.theme = true;
    if (deps.breakpoint) flags.breakpoint = true;
    return Boolean(value[RESOLVE_STYLE]);
  }
  if (!Array.isArray(value)) return false;
  let hasHandle = false;
  for (let i = 0; i < value.length; i += 1) {
    if (inspectStyle(value[i], flags)) hasHandle = true;
  }
  return hasHandle;
}

export function resolveStyle(value) {
  if (!value || typeof value !== "object") return value;
  if (value[RESOLVE_STYLE]) return value[RESOLVE_STYLE]();
  if (!Array.isArray(value)) return value;
  let next = null;
  for (let i = 0; i < value.length; i += 1) {
    const resolved = resolveStyle(value[i]);
    if (resolved !== value[i]) (next ??= value.slice())[i] = resolved;
  }
  return next ?? value;
}

function resolvePropStyle(value) {
  if (typeof value === "function") return (...args) => resolveStyle(value(...args));
  return value ? resolveStyle(value) : value;
}

export { resolveStyle as __resolveStyle };

export function UnistylesProvider({ children }) {
  const themeRev = useSyncExternalStore(subscribeTheme, getThemeSnapshot, getThemeSnapshot);
  const bpRev = useSyncExternalStore(
    subscribeBreakpoint,
    getBreakpointSnapshot,
    getBreakpointSnapshot,
  );
  const interfaceFont = theme()?.fontFamily?.ui;
  return React.createElement(
    ThemeRevisionContext.Provider,
    { value: themeRev },
    React.createElement(
      BreakpointRevisionContext.Provider,
      { value: bpRev },
      React.createElement(
        InterfaceFontContext.Provider,
        { value: interfaceFont === configuredInterfaceFont ? null : interfaceFont },
        children,
      ),
    ),
  );
}

export function getUnistylesStats() {
  return {
    themeListeners: themeListeners.size,
    breakpointListeners: breakpointListeners.size,
    totalListeners: themeListeners.size + breakpointListeners.size,
    themeRevision,
    breakpointRevision,
    themeName,
    breakpoint: activeBreakpoint,
  };
}

export const UnistylesRuntime = {
  get themeName() {
    return themeName;
  },
  get breakpoint() {
    return activeBreakpoint;
  },
  get colorScheme() {
    return currentColorScheme;
  },
  getTheme: theme,
  setTheme(name) {
    if (!themes[name]) throw new Error(`Unknown GPUI theme: ${name}`);
    if (themeName !== name) {
      themeName = name;
      emitTheme();
    }
  },
  updateTheme(name, update) {
    themes[name] = update(themes[name]);
    themeVersions[name] = (themeVersions[name] ?? 0) + 1;
    if (name === themeName) emitTheme();
  },
  setAdaptiveThemes(value) {
    adaptive = value;
    if (value && themes[currentColorScheme] && themeName !== currentColorScheme) {
      themeName = currentColorScheme;
      emitTheme();
    }
  },
};

export const StyleSheet = {
  ...Native.StyleSheet,
  configure(config) {
    themes = config.themes;
    for (const name of Object.keys(themes)) themeVersions[name] = (themeVersions[name] ?? 0) + 1;
    breakpoints = config.breakpoints ?? {};
    sortedBreakpoints = Object.entries(breakpoints).sort((a, b) => a[1] - b[1]);
    activeBreakpoint = resolveBreakpoint(Native.Dimensions.get("window").width);
    adaptive = config.settings?.adaptiveThemes ?? false;
    themeName =
      config.settings?.initialTheme ?? (adaptive ? currentColorScheme : Object.keys(themes)[0]);
    configuredInterfaceFont = theme()?.fontFamily?.ui;
    configured = true;
    emitTheme();
    emitBreakpoint();
  },
  create(factory) {
    const isFactory = typeof factory === "function";
    const usesTheme = isFactory && factory.length > 0;
    const readsRuntime = isFactory && factory.length >= 2;
    const depState = { theme: usesTheme, usesBreakpoint: false, rtUsesBreakpoint: false };
    const sheetDeps = {
      get theme() {
        return usesTheme;
      },
      get breakpoint() {
        return depState.usesBreakpoint || !configured;
      },
    };
    const keyStaticDeps = {
      get theme() {
        return usesTheme;
      },
      get breakpoint() {
        return depState.rtUsesBreakpoint || !configured;
      },
    };
    let cachedThemeName = UNSET;
    let cachedThemeVersion = -1;
    let cachedBreakpoint = UNSET;
    let cachedColorScheme = UNSET;
    let cachedConfigured = false;
    let cachedResolved = null;

    const evaluate = () => {
      const curThemeVersion = themeVersions[themeName] ?? 0;
      if (
        cachedResolved !== null &&
        cachedConfigured === configured &&
        (!usesTheme ||
          (cachedThemeName === themeName &&
            cachedThemeVersion === curThemeVersion &&
            (!readsRuntime || cachedColorScheme === currentColorScheme))) &&
        (!depState.usesBreakpoint || cachedBreakpoint === activeBreakpoint)
      ) {
        return cachedResolved;
      }
      const rtTracker = readsRuntime
        ? {
            set usesBreakpoint(v) {
              if (v) depState.rtUsesBreakpoint = depState.usesBreakpoint = true;
            },
          }
        : null;
      const raw = isFactory ? factory(theme(), runtime(rtTracker)) : factory;
      const width = Native.Dimensions.get("window").width;
      const resolved = Object.create(null);
      for (const key of Object.keys(raw)) {
        const value = raw[key];
        const resolveKeyFn = () => evaluate()[key];
        if (typeof value === "function") {
          resolved[key] = wrapDynamicStyleFn(value, width, depState, resolveKeyFn, sheetDeps);
        } else {
          const entryTracker = { usesBreakpoint: false };
          const item = resolveStyleValue(value, width, entryTracker);
          if (entryTracker.usesBreakpoint) depState.usesBreakpoint = true;
          resolved[key] =
            usesTheme || entryTracker.usesBreakpoint || !configured
              ? tagResolvedStyle(
                  item,
                  resolveKeyFn,
                  entryTracker.usesBreakpoint ? sheetDeps : keyStaticDeps,
                )
              : item;
        }
      }
      cachedThemeName = themeName;
      cachedThemeVersion = curThemeVersion;
      cachedBreakpoint = activeBreakpoint;
      cachedColorScheme = currentColorScheme;
      cachedConfigured = configured;
      cachedResolved = resolved;
      return resolved;
    };

    const initial = evaluate();
    const sheet = {};
    for (const key of Object.keys(initial)) {
      Object.defineProperty(sheet, key, { enumerable: true, get: () => evaluate()[key] });
    }
    return sheet;
  },
};

// Existing consumers retain this API; new app code should use style factories.
export function useUnistyles() {
  const themeRev = use(ThemeRevisionContext);
  const bpRev = use(BreakpointRevisionContext);
  if (themeRev === null || bpRev === null) {
    // Fallback for standalone renders outside <UnistylesProvider>.
    // oxlint-disable-next-line react-hooks/rules-of-hooks
    useSyncExternalStore(subscribeAll, getAllSnapshot, getAllSnapshot);
  }
  return { theme: theme(), rt: runtime() };
}

function themedProps(mappings, props) {
  const { uniProps, ...rest } = props;
  const t = theme();
  const rt = runtime();
  const merged = {
    ...(mappings ? mappings(t, rt) : undefined),
    ...(uniProps ? uniProps(t, rt) : undefined),
    ...rest,
  };
  if (merged.style) merged.style = resolvePropStyle(merged.style);
  if (merged.contentContainerStyle) {
    merged.contentContainerStyle = resolvePropStyle(merged.contentContainerStyle);
  }
  return merged;
}

function GpuiThemedFallback({ Component, mappings, componentProps }) {
  useSyncExternalStore(subscribeAll, getAllSnapshot, getAllSnapshot);
  return jsx(Component, themedProps(mappings, componentProps));
}

/** `draw` returns the element for props whose styles are resolved. */
export function createUnistylesElement(
  Component,
  mappings,
  draw = (props) => jsx(Component, props),
) {
  return function GpuiThemed(props) {
    if (!mappings && !("uniProps" in props)) {
      const flags = { theme: false, breakpoint: false };
      const hasStyle = inspectStyle(props.style, flags);
      const hasContentStyle = inspectStyle(props.contentContainerStyle, flags);
      if (!hasStyle && !hasContentStyle) return draw(props);

      const themeRev = flags.theme ? use(ThemeRevisionContext) : 0;
      const bpRev = flags.breakpoint ? use(BreakpointRevisionContext) : 0;
      if (themeRev === null || bpRev === null) {
        return React.createElement(GpuiThemedFallback, {
          Component,
          mappings,
          componentProps: props,
        });
      }
      const nextStyle = resolvePropStyle(props.style);
      const nextContentStyle = resolvePropStyle(props.contentContainerStyle);
      if (nextStyle === props.style && nextContentStyle === props.contentContainerStyle) {
        return draw(props);
      }
      const nextProps = { ...props };
      if (nextStyle !== props.style) nextProps.style = nextStyle;
      if (nextContentStyle !== props.contentContainerStyle) {
        nextProps.contentContainerStyle = nextContentStyle;
      }
      return draw(nextProps);
    }

    const themeRev = use(ThemeRevisionContext);
    const bpRev = use(BreakpointRevisionContext);
    if (themeRev === null || bpRev === null) {
      return React.createElement(GpuiThemedFallback, {
        Component,
        mappings,
        componentProps: props,
      });
    }
    return draw(themedProps(mappings, props));
  };
}

// An object, as Unistyles returns. A function with one parameter is a callback that draws an icon
// in some places that take a component or such a callback.
export function withUnistyles(Component, mappings) {
  const render = createUnistylesElement(Component, mappings);
  return forwardRef(function GpuiThemedForwardRef(props, ref) {
    return render(ref === null ? props : { ...props, ref });
  });
}
