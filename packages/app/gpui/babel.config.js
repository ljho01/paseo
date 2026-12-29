// One GPUI bundle runs on macOS, Linux and Windows, so `Platform.OS` is the host
// the runtime reports, and @react-native-gpui/core turns Metro's platform
// inlining off. In release bundles babel-preset-expo still folds `Platform.OS` to
// the Metro platform ("desktop") and `Platform.select` to the branch of that
// name, which loses `macos`. Plugins visit a node before presets do, so skipping
// the one and spelling the other as `Platform["select"]` keeps the runtime reads.
function keepRuntimePlatform({ types: t }) {
  return {
    name: "paseo-gpui-runtime-platform",
    visitor: {
      MemberExpression(path) {
        if (path.matchesPattern("Platform.OS")) path.skip();
      },
      CallExpression(path) {
        const callee = path.get("callee");
        if (!callee.matchesPattern("Platform.select")) return;
        callee.node.computed = true;
        callee.node.property = t.stringLiteral("select");
      },
    },
  };
}

/** Whether `path` is a value out of a style, as `styles.icon.color` or `styles[tone].color`. */
function isStyleValue(path) {
  const style = path.get("object");
  const sheet = style.isMemberExpression() && style.get("object");
  if (!sheet || !sheet.isIdentifier()) return false;
  const binding = path.scope.getBinding(sheet.node.name)?.path;
  const created = binding?.isVariableDeclarator() && binding.get("init");
  return Boolean(
    created &&
    created.isCallExpression() &&
    created.get("callee").matchesPattern("StyleSheet.create"),
  );
}

function isComponentOrHook(path) {
  const declared = path.findParent((parent) => parent.isVariableDeclarator());
  return /^(use)?[A-Z]/.test(path.node.id?.name ?? declared?.node.id.name ?? "");
}

// Unistyles gives the web a CSS variable for a color of the theme, so a component may read
// `styles.icon.color` once and keep it, as the React Compiler makes it do. The adapter here gives
// the color itself. A component that reads one therefore renders again with the theme, and stays
// out of the compiler.
function keepStyleValuesCurrent({ types: t }) {
  return {
    name: "paseo-gpui-style-values",
    visitor: {
      Program(program) {
        const themes = new Map();
        const dependencies = new Set();
        const useUnistyles = program.scope.generateUidIdentifier("useUnistyles");
        program.traverse({
          MemberExpression(path) {
            if (!isStyleValue(path)) return;
            const functions = path.getAncestry().filter((ancestor) => ancestor.isFunction());
            const component = functions.at(-1);
            if (!component || !isComponentOrHook(component)) return;
            if (!themes.has(component)) {
              themes.set(component, component.scope.generateUidIdentifier("theme"));
            }
            for (const { parentPath: hook } of functions) {
              const [, list] = hook.isCallExpression() ? hook.get("arguments") : [];
              if (!list?.isArrayExpression() || dependencies.has(list.node)) continue;
              dependencies.add(list.node);
              list.pushContainer("elements", t.cloneNode(themes.get(component)));
            }
          },
        });
        if (themes.size === 0) return;
        for (const [component, theme] of themes) {
          component.ensureBlock();
          const { body } = component.node;
          body.directives.push(t.directive(t.directiveLiteral("use no memo")));
          body.body.unshift(
            t.variableDeclaration("const", [
              t.variableDeclarator(
                theme,
                t.memberExpression(
                  t.callExpression(t.cloneNode(useUnistyles), []),
                  t.identifier("theme"),
                ),
              ),
            ]),
          );
        }
        program.unshiftContainer(
          "body",
          t.importDeclaration(
            [t.importSpecifier(useUnistyles, t.identifier("useUnistyles"))],
            t.stringLiteral("react-native-unistyles"),
          ),
        );
      },
    },
  };
}

module.exports = function (api) {
  api.cache(true);
  return {
    presets: [
      [
        require.resolve("babel-preset-expo"),
        {
          unstable_transformImportMeta: true,
          // The preset picks this from an engine name that Metro does not pass on, and then
          // lowers classes and async functions for engines far older than V8.
          unstable_transformProfile: "hermes-stable",
        },
      ],
    ],
    plugins: [
      keepRuntimePlatform,
      [require.resolve("react-native-unistyles/plugin"), { root: "../src" }],
    ],
    // `reactCompiler` in app.config.js reaches the preset through Expo's Metro transformer only.
    // This is what the preset does with it. The files here stay as they are: the adapters read the
    // current theme from their module, which the compiler takes for a constant.
    overrides: [
      {
        exclude: [/[/\\]node_modules[/\\]/, __dirname],
        plugins: [
          keepStyleValuesCurrent,
          [
            require.resolve("babel-plugin-react-compiler"),
            { target: "19", panicThreshold: "none" },
          ],
        ],
      },
    ],
  };
};
