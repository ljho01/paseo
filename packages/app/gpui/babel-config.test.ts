import { transformSync } from "@babel/core";
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, test } from "vitest";

const GPUI_DIR = import.meta.dirname;
const previousNodeEnv = process.env.NODE_ENV;

// `react-native bundle --dev false` sets NODE_ENV=production and Metro's babel
// transformer reports the bundle platform as the caller.
function transformReleaseModule(source: string, filename = "../src/release-module.tsx"): string {
  process.env.NODE_ENV = "production";
  const result = transformSync(source, {
    filename: path.join(GPUI_DIR, filename),
    root: GPUI_DIR,
    configFile: path.join(GPUI_DIR, "babel.config.js"),
    caller: { name: "metro", bundler: "metro", platform: "desktop" } as never,
    babelrc: false,
  });
  return result?.code ?? "";
}

afterEach(() => {
  process.env.NODE_ENV = previousNodeEnv;
});

describe("GPUI release babel config", () => {
  test("keeps Platform.OS a runtime read so one bundle serves macOS, Linux and Windows", () => {
    const code = transformReleaseModule(
      'import { Platform } from "react-native";\nexport const isMac = Platform.OS === "macos";\n',
      "../src/release-module.ts",
    );

    expect(code).toMatch(/Platform\.OS\s*===\s*"macos"/);
  });

  test("keeps Platform.select a runtime read so a macos branch is chosen", () => {
    const code = transformReleaseModule(
      'import { Platform } from "react-native";\nexport const font = Platform.select({ macos: "system", default: "normal" });\n',
      "../src/release-module.ts",
    );

    expect(code).toMatch(/Platform\["select"\]\(\{\s*macos:\s*"system"/);
  });

  test("still folds development globals in a release bundle", () => {
    const code = transformReleaseModule(
      "export const dev = __DEV__;\n",
      "../src/release-module.ts",
    );

    expect(code).toMatch(/dev\s*=\s*false/);
  });

  test("leaves classes and async functions to the engine", () => {
    const code = transformReleaseModule(
      "export class Store { async load() { await this.open(); } open() {} }\n",
      "../src/release-module.ts",
    );

    expect(code).toMatch(/class Store/);
    expect(code).toMatch(/async load\(\)/);
    expect(code).toMatch(/await this\.open\(\)/);
  });

  test("redirects react-native primitives under src to Unistyles component wrappers", () => {
    const code = transformReleaseModule(`
      import React from "react";
      import { Pressable, ScrollView, Text, View } from "react-native";
      export function Card() {
        return (
          <ScrollView>
            <Pressable>
              <View><Text>hi</Text></View>
            </Pressable>
          </ScrollView>
        );
      }
    `);

    expect(code).toContain("react-native-unistyles/components/native/View");
    expect(code).toContain("react-native-unistyles/components/native/Text");
    expect(code).toContain("react-native-unistyles/components/native/Pressable");
    expect(code).toContain("react-native-unistyles/components/native/ScrollView");
  });

  test("compiles the components of the app, as Electron's build does, and no package's or adapter's", () => {
    const source = `
      export function Row({ items }) {
        const shown = items.filter(Boolean);
        return <List items={shown} />;
      }
    `;

    expect(transformReleaseModule(source)).toContain("react/compiler-runtime");
    for (const filename of ["node_modules/a-package/row.jsx", "adapters/row.jsx"]) {
      expect(transformReleaseModule(source, filename)).not.toContain("react/compiler-runtime");
    }
  });

  test("renders the editor's panels again although their elements are the same objects", () => {
    const panels = "../../paseo-code-editor/src/panels.tsx";
    const source = readFileSync(path.join(GPUI_DIR, panels), "utf8");

    expect(transformReleaseModule(source, panels)).not.toContain("react/compiler-runtime");
  });

  test("renders the components with the theme that read a color out of a style", () => {
    const code = transformReleaseModule(`
      import { useMemo } from "react";
      import { StyleSheet } from "react-native-unistyles";
      export const Box = () => <Glyph style={styles.icon} />;
      export const colorOf = (tone) => styles[tone].color;
      export function Dot({ tone }) {
        const dot = useMemo(() => ({ color: styles[tone].color }), [tone]);
        return <Glyph dot={dot} />;
      }
      export const Icon = memo(() => <Glyph color={styles.icon.color} />);
      const styles = StyleSheet.create((theme) => ({ icon: { color: theme.ink } }));
    `);
    const [unchanged, readers] = code.split("function Dot");

    expect(unchanged).toContain("memo_cache_sentinel");
    expect(unchanged).not.toContain(".useUnistyles");
    expect(readers).not.toContain("memo_cache_sentinel");
    expect(readers).toMatch(/\[tone, ?_theme\d*\]/);
    expect(readers.match(/\(0, ?_reactNativeUnistyles\.useUnistyles\)\(\)\.theme/g)).toHaveLength(
      2,
    );
    expect(readers).not.toMatch(/[^.\w]_useUnistyles/);
  });
});
