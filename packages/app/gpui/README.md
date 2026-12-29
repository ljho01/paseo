# Experimental GPUI client

Run Paseo's existing React Native app in a native GPUI window on Linux or macOS. This is
a community starting point: the real workspace UI runs, but terminal/diff
renderers and several native services still need porting. The normal desktop
build remains Electron. On macOS the app starts the daemon of its checkout or its bundle, unless one
already runs; on Linux it connects to a separately running daemon.

## Nightly experimental downloads

Experimental GPUI tester builds (`Paseo-GPUI-NATIVE-EXPERIMENTAL-*`) are published inside each
[Paseo Nightly prerelease](https://github.com/getpaseo/paseo/releases); see the
[Nightly release notes](../../../docs/release.md#nightly) for build details and asset names.

Both macOS (15+, Apple silicon) and Linux (x64, graphical desktop with Vulkan) builds require a
separately running Paseo daemon. Use Direct connection or paste a pairing link (QR scanning is
unavailable), and download updates manually. Electron remains the default desktop download and
auto-update channel.

## Run it

Start from the repository's [development setup](../../../docs/development.md).
A fresh checkout needs the root dependencies and workspace build outputs:

```sh
npm ci
npm run build:server
npm run gpui:install
EXPO_PUBLIC_LOCAL_DAEMON=localhost:6768 npm run dev:gpui
```

Use an already-running compatible daemon and replace `localhost:6768` with its
endpoint. The address is inlined at bundle time. The app's normal connection/authentication rules apply.

Without `EXPO_PUBLIC_LOCAL_DAEMON`, the macOS app manages the daemon of `PASEO_HOME` as the Electron
app does. It shares that home with an installed Paseo: it never stops or replaces a daemon it did not
start, except when you confirm it.
Set `PASEO_HOME` and `HOME` to keep a development build away from yours, and give the new home a
`config.json` with a `daemon.listen` of its own, or it takes port 6767.

You also need Rust stable through rustup, CMake, Ninja, Clang, Linux X11/Wayland
development libraries, and Vulkan. The tested Linux x86_64 host already had
most build tools; it additionally needed `libxkbcommon-x11-dev`. Microphone capture links ALSA, so
install `libasound2-dev` (Debian, Ubuntu) or `alsa-lib-devel` (Fedora). A clean-machine
prerequisite check is still needed. The first native build downloads dependencies
and builds Rust/C++; allow several minutes and several GB of disk. It also fetches
`libghostty-vt` for the [terminal host](../../paseo-ghostty-terminal/README.md), which
needs libclang.

`dev:gpui` bundles the app, autolinks native modules, builds, and opens the window.
Restart after editing. It uses an offline production JavaScript bundle (`paseo.bundle`)
executed by V8 14.6 (`@react-native-gpui/v8`); Fast Refresh is not wired
into this launcher. `build:gpui` builds without opening a window.
`gpui:bundle -- --dev false` writes the bundle to `.artifacts/gpui/`: the
JS source (`paseo.bundle`), its source map, and assets. Bundle validation checks
that the real routes are present and that no `react-native-webview` modules
were included.

## Links, the command line and quitting (macOS)

- `paseo://` links reach `src/gpui-desktop/open-requests.ts`, also the one that starts the app.
  `adapters/paseo-links.js` keeps them from Expo Router, which would show an error page for them.
- The program takes one folder as a project to open, and any other arguments as a command of the CLI
  (`desktop/src/services/launch.rs`). A second start hands its arguments to the running app, which
  opens a window for them, and ends.
  Set `PASEO_DISABLE_SINGLE_INSTANCE_LOCK=1`, or a different `RN_GPUI_APP_DATA_DIR`, to run two.
- Settings > General > Command line links `~/.local/bin/paseo` to `bin/paseo` in the app's resources
  (`desktop/src/services/integrations.rs`). Set `HOME` to try it without touching yours.
- Each window runs the app's JavaScript in a runtime of its own, in the one process
  (`desktop/src/services/windows.rs`). Rust keeps what windows share: it writes the files of
  `adapters/async-storage.js` and tells the other windows (`storage.rs`), and it deletes an attachment
  only when no window needs it (`attachments.rs`). A service that answers later or sends events keeps
  the window that asked, and forgets it in `services::windows` when the window has closed.
- Quitting waits for drafts to be saved and for the daemon the app launched to stop, unless the user
  keeps it running. Every step has a limit (`desktop/src/services/quit.rs`).
- Try links with a packaged app: macOS takes the URL scheme from its `Info.plist`.

## First start after the Electron app (macOS)

The first start takes over what the Electron app keeps on this Mac: hosts and device keys, settings,
shortcuts, layouts, drafts with their files, allowed link types, the window, and the sign-ins of the
built-in browser. `desktop/src/services/migration.rs` runs before the app's JavaScript and reads
Chromium's files itself, because no Electron version can export them. Electron may be running, and
its files are never opened for writing.

- Only a released app reads the installed profile. Compile it with `PASEO_GPUI_RELEASED=1`, which
  does not build with the `test-driver` and `visual-capture` features. Any other packaged app starts
  empty.
- For a development build, name a profile with `PASEO_IMPORT_ELECTRON_PROFILE`. The installed one is
  refused there too, so use what `parity/seed-electron-profile.mjs` makes.
  `parity/first-start.mjs` starts both apps on it and compares them.
- `electron-import.json` in the app data folder says how it went, and `[migration]` lines in the log
  say what came. After a failure the next start tries again, three times in all. Delete the whole app
  data folder to import again: an app in which somebody has made something imports nothing.
- The client id stays behind. With the same one, the daemon would give both apps one session, and
  each time one app connects, the other would stop getting updates of the chats it shows.
- What Chromium holds in memory is not seen. A change made in Electron less than a minute before may
  be missing.

## Package the app for macOS

`package-macos` builds an app that needs neither Node nor this repository: it carries Node, the
daemon and the `paseo` command (`packaging/daemon-payload.mjs`). On an Apple Silicon Mac, install the
dependencies above plus Xcode, CMake and Ninja, then run from the repository root:

```sh
npm run gpui:install && npm run build:server && npm run build:daemon-web-ui
export MACOSX_DEPLOYMENT_TARGET=15.0 NODE_OPTIONS=--max-old-space-size=6144
export RN_GPUI_NATIVE_DEPS_CACHE="$PWD/.artifacts/gpui/macos/native-deps"
npm run gpui:package-macos -- --node "<path to node>"
node packages/app/gpui/verify-macos-package.mjs ".artifacts/gpui/macos/dist.noindex/Paseo GPUI.app"
node scripts/gpui.mjs package-macos-dmg \
  ".artifacts/gpui/macos/dist.noindex/Paseo GPUI.app" .artifacts/gpui/macos/dmg
```

- `desktop/release.json` holds the bundle ID, the name, the signing identity, the Node version, the
  update feed and its public keys. The build script of the native app and the packaging read it. Set
  `PASEO_GPUI_RELEASE_CONFIG` to another file to build with other values.
- `--node` is the official build from nodejs.org, in the version that `release.json` names. The
  default is the Node that runs the command.
- Set `PASEO_GPUI_RELEASED=1` for the app that people install, and only for it. Without it nobody
  finds what they had in the Electron app.
- Keep `MACOSX_DEPLOYMENT_TARGET` aligned with `desktop/desktop.json`. It controls the macOS API of
  Rust and CMake.
- Install Xcode's Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`) for a release.
  Without it the app compiles its shaders at each start.
- Do not build the app into a folder that Spotlight indexes. macOS would register the copy for
  `paseo:` links. It skips folders whose names end in `.noindex`.
- `symbols/` next to the app has the source map of the JavaScript. Keep it with the release: it names
  the lines of a crash report.

The app is signed ad hoc. `node scripts/gpui.mjs sign-macos <app> <identity>` signs it again with
another identity, and the nightly workflow notarizes it. An ad-hoc app needs the library-validation
exception to load its own libraries. A successful launch on a Mac with SIP disabled does not test
that; use a Mac with SIP enabled.

Two scripts drive a packaged app without opening a window. They need `--features test-driver` in
the package and the fixture daemon of `parity/`:

| Script                    | What it checks                                                                     |
| ------------------------- | ---------------------------------------------------------------------------------- |
| `parity/packaged-app.mjs` | The daemon and the CLI run from the app, and a crash of the JavaScript restarts it |
| `parity/updates.mjs`      | An update from a feed on this Mac, with test keys, and every way it can fail       |

## Release an update

The app reads one file per channel from `updates.feedUrl`, such as `stable-macos-arm64.json`. It
installs an archive only if the file is signed with a key that the app was built with, the archive
has the size and the hash in the file, and the app inside has the same bundle ID, the same signing
team and a newer version. `packaging/update-feed.mjs` says how to make a key.

```sh
node scripts/gpui.mjs update-feed --archive <zip of package-macos-dmg> --key <private key> \
  --channel nightly --rollout-hours 24 --notes <file>
```

Upload the archive before the feed. An app without a `feedUrl` says that updates are unavailable.

Namespace GUI testing needs an active remote desktop session; SSH alone can leave
GPUI waiting for a display. Use Namespace's `devbox desktop` commands before
launching the app. Keep Cargo's generated debug-symbol symlink intact when
rebuilding; the packager copies its contents alongside the installer.

## Rules for working on this target

iOS, Android, web, and macOS all run from the same app code. This target does too.

- **Change the app as little as possible.** Add what GPUI needs in GPUI-specific
  code. Do not edit shared app code to make GPUI work.
- **Select GPUI code with a GPUI-specific Metro rule.** A `.gpui.ts` / `.gpui.tsx`
  file sits next to the `.native` and `.web` files it stands in for.
  `desktop/metro.config.js` prepends `gpui.<ext>` entries to
  `resolver.sourceExts`, so Metro resolves `.gpui.*` ahead of `.desktop.`,
  `.native.`, and base extensions. No other target (iOS, Android, web, or
  Electron) resolves `.gpui.*`. `adapters/` holds package-level redirects only.
- **Fill the branches where it matters.** A piece the app needs and GPUI lacks,
  such as markdown, selection in the chat, or diffs, gets a GPUI implementation
  behind the interface the app already uses.
- **Fix the renderer, not the React code.** When something looks or behaves
  wrong only on GPUI, such as the tab track, the same React code is correct on
  every other platform. The defect is in [getpaseo/react-native-gpui](https://github.com/getpaseo/react-native-gpui); fix it there.

## Approach and renderer choice

```text
Existing Paseo RootApp + Expo Router + state/client/plugin code
                         |
                  React in V8
                         |
               React Native Fabric
                         |
              Rust GPUI native renderer
                         |
                  Linux GPU window

Existing Paseo client <-- WebSocket --> separately running Node daemon
```

The separate npm project is deliberate: the selected runtime uses RN 0.87.1,
while Paseo's mobile app uses RN 0.86.3. Metro redirects native dependencies to
that installation and resolves the rest from the app. This avoids changing the
mobile dependency baseline just to try another renderer. It also creates a
version-maintenance cost that needs testing before this becomes a supported target.

The choice was to preserve the existing app's RN component and library contracts:

| Candidate                                                                                                                           | Integration model                                                                                                | Consequence for this experiment                                                                                                                                                                                                  |
| ----------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Streetwriters react-native-gpui](https://github.com/streetwriters/react-native-gpui/tree/de11aa265e6fb36c80e8a30315bce6d34a9be7d6) | React Native Fabric, Hermes, and GPUI, with ports of screens, gestures, Reanimated/worklets, safe areas, and SVG | Chosen because it lets the existing RN app reach a real Linux window with targeted adapters. These ports are still experimental.                                                                                                 |
| [natew/react-native-gpui](https://github.com/natew/react-native-gpui/tree/b2254543357f02fdd983d0d8a584d1d1bd93f5da)                 | Custom React reconciler with an RN-like component surface; its README targets macOS arm64/Metal                  | Useful implementation reference. Running this Linux app would also require platform work and compatibility with the RN libraries it imports.                                                                                     |
| [GPUIX](https://github.com/remorses/gpuix)                                                                                          | Custom React/Solid renderer, its own JSX primitives, and Node-API native bindings; supports Bun/Node execution   | Also native GPUI, with interesting packaging and specialized surfaces. Adopting it would require replacing or adapting Paseo's RN component/library contracts. It remains an alternative worth testing, not a rejected renderer. |
| Existing Electron target                                                                                                            | RN Web inside Chromium, with the desktop host bridge                                                             | Preserves the working desktop feature set, but does not answer the experiment's question of running the app through a native renderer.                                                                                           |

This is an integration choice, not a performance comparison. There are no
controlled CPU, memory, startup, or frame-time results against these alternatives.

## What belongs in the change

| Area                                                                   | Why it is here                                                                                                                                                                                                                                                                  |
| ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `packages/app/gpui/package.json` and `package-lock.json`               | Pinned tarballs from a [getpaseo/react-native-gpui](https://github.com/getpaseo/react-native-gpui/releases) release (`paseo-*`) for `@react-native-gpui/{cli,codegen,core,driver,v8}` and the seven `@react-native-gpui/*` modules.                                             |
| `packages/app/gpui/desktop/Cargo.lock`                                 | Pins Rust crates for the desktop shell (`../node_modules/@react-native-gpui/core/ReactGpui/...` path dependencies).                                                                                                                                                             |
| `desktop/`, `index.js`, `routes.js`, Metro/Babel config, root launcher | Register the full app, select the native runtime, compile native services, and bundle the actual route graph. The explicit route context prevents an apparently successful build with no app routes.                                                                            |
| `adapters/`                                                            | Desktop implementations of npm packages used by the app, plus explicit unavailable-capability implementations for mobile packages. Limited ports, not complete replacements for Expo/Unistyles. App-module overrides live next to the shared files as `.gpui.ts` / `.gpui.tsx`. |
| Shared app edits                                                       | One capability gate for alpha-mask shimmer. GPUI shows the logo and labels without that effect. Existing web/iOS/Android paths keep their behavior.                                                                                                                             |
| Native tests and this guide                                            | Make the working slice reproducible and give contributors bounded follow-up work.                                                                                                                                                                                               |

### Testing changes against a local fork checkout

To build Paseo against a local checkout of `getpaseo/react-native-gpui` instead of the pinned release:

```sh
npm run gpui:install -- --local /path/to/react-native-gpui
```

You can also pass the path via `PASEO_GPUI_LOCAL=/path/to/react-native-gpui npm run gpui:install`.
This installs locked dependencies and the seven `@react-native-gpui/*` modules from the release, then packs `@react-native-gpui/{cli,codegen,core,v8}` from the local checkout into `packages/app/gpui/node_modules/@react-native-gpui/` without modifying `package.json` or `package-lock.json`. Re-run the same command after editing the fork, then rebuild (`npm run build:gpui` or `npm run dev:gpui`). Run `npm run gpui:install` without `--local` to restore the release packages.

GPUI remains a pinned Cargo git dependency. Prebuilt V8 binaries (`libv8.so` / `libv8.dylib` and headers) are fetched and SHA-256 verified by `@react-native-gpui/v8/scripts/fetch-binaries.mjs`, and the C++ runtime is built or fetched when needed.

## Working slice and limits

Verified on Linux x86_64 and macOS arm64: all 24 app routes in the bundle, connection to the
daemon, the real project/workspace sidebar, opening an existing workspace,
existing message rendering, and native composer typing/deletion. The default native
regression restores existing drafts and does not send a message (an opt-in
Enter-to-send check sends a disposable test message when
`PASEO_GPUI_TEST_ALLOW_SEND=1` is set). Rust tests cover
SHA-256/random-byte bounds and real SQLite parameter binding/transaction rollback.
The macOS build also passed draft restoration after restarting the native process.

The following are not feature-parity claims:

| Area                               | Current state                                                                                                                                                      |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Styling                            | Adapter evaluates existing Unistyles theme/style factories and breakpoints. No Nitro shadow-tree integration. Full theme/resize behavior needs QA.                 |
| Storage/crypto/localization        | Native filesystem + SQLite + SHA-256 + OS randomness. Intl ships English locale data and IANA time zones. The Rust service contains Linux-specific OS access.      |
| Clipboard/files                    | Text clipboard, native file dialogs, PNG/JPEG picking, and download/export adapters exist. End-to-end dialog/transfer coverage is still missing.                   |
| Voice mode/dictation/display awake | Dictation works on macOS and Linux, the rest on macOS. Echo cancellation and noise suppression need real devices, so no test covers them.                          |
| Camera/push                        | Unavailable. Requests either report the missing capability or use the app's existing unavailable-capability implementation.                                        |
| Image conversion/image clipboard   | Unavailable. The picker accepts PNG/JPEG without conversion.                                                                                                       |
| Document previews                  | A plugin's `DocumentFrame` shows PDFs and pictures with WebKit on macOS. Not on Linux.                                                                             |
| Mermaid                            | [`paseo-mermaid`](../../paseo-mermaid/README.md) runs Mermaid in a second V8 and paints its diagrams.                                                              |
| Built-in browser, HTML previews    | macOS shows pages with the system's WebKit, through [`paseo-browser`](../../paseo-browser/README.md). Agents and remote hosts can use it. Not on Linux.            |
| Terminals                          | No GPUI terminal yet. GPUI falls through to the mobile view, which expects an Expo `PaseoTerminal` component.                                                      |
| Diffs                              | [`paseo-diff-view`](../../paseo-diff-view/README.md) paints the lines. Layout, hit testing, selection and review are the web's.                                    |
| Source files                       | [`paseo-code-editor`](../../paseo-code-editor/README.md) paints the editor. Commands, undo, Find and Vim are CodeMirror's.                                         |
| Plugins                            | They get the native platform, not `web`, so one that needs a DOM does not work. [What bundles meet here](../../../docs/plugins.md#client-bundles-in-the-gpui-app). |
| Other platforms                    | Linux x86_64 and macOS arm64 have been exercised. Windows remains unverified.                                                                                      |

The packaged macOS app takes 446 MB, of which the daemon with its Node is 280 MB, V8 is 77 MB, the
app's own program is 65 MB and its JavaScript is 18 MB. Its ZIP is 145 MB. Electron's Paseo 0.22.4
takes 562 MB, and 204 MB when it is packed the same way.

## Experiments to pick up

Each experiment should preserve the real app and demonstrate a user workflow.

1. **Native terminal.** Add `terminal-emulator.gpui.tsx` beside
   [`terminal-emulator.tsx`](../src/components/terminal-emulator.tsx), implementing
   the raw byte-stream contract in
   [`terminal-emulator-contract.ts`](../src/components/terminal-emulator-contract.ts)
   with native `libghostty-vt` as the emulator. Do not port the mobile
   `PaseoTerminalView`: its cell frames come from a headless xterm running in JS.
   Verify resize/replay, keyboard/IME/paste, scrollback/selection, and the existing
   Unicode corpus. [Terminal rendering](../../../docs/terminal-rendering.md)
   describes the behavior to match.
2. **Diff surface.** Keep `src/git/diff-document`'s model and review actions;
   add GPUI text measurement and painting instead of the Skia surface. Test
   unified/split views, wrapping, scrolling, selection, and inline reviews on
   large real diffs. The [C++ layout experiment](../modules/paseo-diff-prototype/README.md)
   is a separate candidate for shared geometry; it is not a finished renderer.
3. **Native services and styling.** Exercise dialogs, downloads, clipboard,
   persistence/restart, theme switching, resizing, and focus. Replace the narrow
   adapters with complete implementations only where the app needs them.
4. **Portability and packaging.** Build on clean Linux, then macOS/Windows. Replace
   Linux-only randomness/timezone access, check font/shaping and IME behavior, and
   verify relocatable libraries/assets. Measure a release build and a controlled
   workflow before claiming a performance or size improvement.
5. **Bundled daemon, independently.** First run the unchanged daemon under Bun
   in isolation. Verify PTY/native dependencies, terminal-worker subprocesses,
   provider launches, and dynamic plugins. Then compare standalone/AOT packaging
   and size. This branch neither ports the daemon nor embeds it in the UI process.
   With Node, `Contents/Resources` needs the files `desktop/src/services/daemon_runtime.rs`
   looks for: `daemon/bin/node`, the production dependencies of the server and the CLI in
   `daemon/node_modules`, and `desktop/bin/paseo` as `bin/paseo`. Sign Node with
   `allow-jit` and `disable-library-validation`, since the server loads native addons.

A Rust/GPUI terminal or diff painter can share desktop implementation across the
upstream renderer's supported OSes. Reusing it on mobile still requires mobile
bindings and graphics integration; choosing Rust or C++ alone does not provide that.

## Verification

Run the normal checks from the root. `.gpui.ts` and `.gpui.tsx` files in
`packages/app/src` and `packages/app/modules` are checked by root `typecheck`
and `lint`, while `packages/app/gpui/adapters/` is excluded from the mobile
TypeScript project.

```sh
npm run typecheck
npm run lint
npm run format:check
```

For the native UI regression, use a daemon with an existing workspace and build
with the driver. Run the native app on an isolated display when testing on a
machine in use:

```sh
EXPO_PUBLIC_LOCAL_DAEMON=localhost:6768 npm run build:gpui -- --features test-driver,visual-capture
RN_GPUI_TEST_DRIVER=1 RN_GPUI_TEST_DRIVER_TOKEN=local-test \
RN_GPUI_DEV_MODE=0 RN_GPUI_BUNDLE="$PWD/.artifacts/gpui/paseo.bundle" \
RN_GPUI_ASSETS_DIR="$PWD/.artifacts/gpui/assets/assets" \
xvfb-run -a -s '-screen 0 2560x1600x24' \
packages/app/gpui/desktop/target/debug/react-native-gpui-paseo-gpui
```

Use the printed `RN_GPUI_TEST_DRIVER_PORT` in another shell:

```sh
PASEO_GPUI_TEST_URL=ws://127.0.0.1:PORT PASEO_GPUI_TEST_TOKEN=local-test \
npx vitest run packages/app/gpui/native.test.ts --bail=1
```

Without a driver URL the test is skipped. The default suite restores drafts and
sends no messages; to include the Enter-to-send test (which clears the composer
and sends `GPUI Enter <timestamp>\nline2` to the first workspace), run against a
disposable workspace and session with `PASEO_GPUI_TEST_ALLOW_SEND=1`. Put
diagnostic logs/captures in `.artifacts/gpui/`; do not commit them or publish
private workspace contents as QA.

### Driving Paseo GPUI with `agent-gpui`

`@react-native-gpui/driver` provides both the TypeScript client used by
`driver-client.ts` and the `agent-gpui` CLI. Launch a driver-enabled build
inside `xvfb-run` and drive the UI by `@eN` ref or `#testID`:

```sh
AGENT_GPUI="npx --prefix packages/app/gpui agent-gpui --session paseo-qa"
xvfb-run -a -s '-screen 0 2560x1600x24' sh -c "
  set -e
  trap '$AGENT_GPUI close >/dev/null 2>&1 || true' EXIT
  $AGENT_GPUI open packages/app/gpui/desktop/target/debug/react-native-gpui-paseo-gpui \
    --headed --bundle .artifacts/gpui/paseo.bundle --env RN_GPUI_DEV_MODE=0
  $AGENT_GPUI wait --idle
  $AGENT_GPUI snapshot -i
  # Requires Search to be visible in the sidebar (default layout), or pick an @eN ref from snapshot -i:
  $AGENT_GPUI click '#sidebar-search'
  $AGENT_GPUI press Escape
  $AGENT_GPUI keydown Control
  $AGENT_GPUI press Tab
  $AGENT_GPUI keyup Control
  $AGENT_GPUI logs --limit 20
  $AGENT_GPUI perf
  $AGENT_GPUI screenshot .artifacts/gpui/qa.png
"
```

### V8 Inspector (CDP) in Debug builds

Debug builds compile `rn-gpui-sys` with `opt-level = 0`, which wires
`v8_inspector::V8Inspector` into React Native's `jsinspector_modern` for
`Runtime`, `Debugger`, `Profiler`, and `HeapProfiler` over Metro's inspector
proxy (Release builds omit the inspector).

Start Metro on a chosen port, then launch the Debug binary with `RN_GPUI_DEV_MODE=1`:

```sh
(cd packages/app/gpui && PASEO_RENDERER=gpui EXPO_PUBLIC_LOCAL_DAEMON=127.0.0.1:6768 \
  node node_modules/react-native/cli.js start --host 127.0.0.1 --port 8086 --config desktop/metro.config.js)

RN_GPUI_DEV_MODE=1 RN_GPUI_DEV_HOST=127.0.0.1 RN_GPUI_DEV_PORT=8086 \
  packages/app/gpui/desktop/target/debug/react-native-gpui-paseo-gpui
```

Discover the target from `http://127.0.0.1:8086/json/list` and connect to its
`webSocketDebuggerUrl` with Chrome DevTools or a WebSocket CDP client (Metro
requires a local `Origin` header such as `http://127.0.0.1:8086` on the
WebSocket upgrade).

For border and hover regressions, bundle the isolated scene from `packages/app/gpui`:

```sh
PASEO_RENDERER=gpui node node_modules/react-native/cli.js bundle --platform desktop \
  --entry-file appearance-regression.fixture.js --config desktop/metro.config.js \
  --bundle-output ../../../.artifacts/gpui/appearance.bundle --dev false --max-workers 1
```

Launch the driver-enabled executable with `RN_GPUI_BUNDLE` pointing at that bundle.
Run `native.test.ts` from the root with the driver URL/token above and
`PASEO_GPUI_TEST_SCENE=appearance`. It checks the rendered border pixels,
Pressable hover callbacks and render props, and hover across nested controls.
No daemon is needed for this scene.

For the workspace pane page and the sidebar resize cursor, bundle `pane-surface-regression.fixture.js`
the same way and set `PASEO_GPUI_TEST_SCENE=pane-surface` for `pane-surface.native.test.ts`. The driver does
not report a node's cursor, so also launch the binary with `RUST_LOG=react_native_gpui::style=debug`, redirect
its output to a file, and pass that path as `PASEO_GPUI_TEST_APP_LOG`. The renderer prints each cursor it
resolves there, and the scene gives a cursor to the resize handle alone. No daemon is needed.

For the daemon the app manages and for SSH hosts, run `parity/managed-daemon.mjs`. It names the
bundle it needs. It starts everything in folders of its own, sshd included.

To see what a change costs, run `parity/perf.mjs`. It switches workspaces, streams, reopens a long
chat, types, idles and more, in both apps, and prints instructions, which other work on the Mac does
not change. It needs a daemon of its own that `parity/perf-fixture.mjs` filled once. Compare runs of
the same daemon only.

For voice mode and dictation, start `parity/daemon.mjs --voice` with a `--root` of its own. It adds a speech
service that always hears the same sentence, and an agent that speaks its answers. `parity/launch.mjs`
gives the app files for the microphone and the speakers, in `audio/` of its data folder: copy a recording of a voice to
`input.wav` to speak, and find what was played in `output.wav`. The daemon keeps what it heard in
`<root>/voice/`. See [Testing without devices](node_modules/@react-native-gpui/audio-capture/docs/audio-capture.md#testing-without-devices).

For the terminal painter, bundle `terminal-regression.fixture.js` the same way and set
`PASEO_GPUI_TEST_SCENE=terminal` for `terminal.native.test.ts`. It checks the pixels of colors,
attributes, box drawing, wide characters, every cursor shape and a theme change, then drags a selection,
copies it from the context menu and right-clicks a program that tracks the mouse. It writes
screenshots to `.artifacts/gpui/terminal/`. It clicks to move focus, so it needs a driver that
reaches an active window. On macOS launch the app with `RN_GPUI_CONTEXT_MENU=gpui`, since the driver
cannot read a native menu. No daemon is needed.

For tab drag and drop, run the full app against an isolated daemon with a disposable workspace listed
first in the sidebar, then set `PASEO_GPUI_TEST_SCENE=tab-drag` for `tab-drag.native.test.ts`. It
rearranges tabs and expects a single pane to start with. Run it after upgrading the renderer: it checks
that a drop still arrives before the dragged tab's drag end. CI does not run it.

For several windows, run the full app the same way, with two agents in that workspace, and set
`PASEO_GPUI_TEST_SCENE=multi-window` for `multi-window.native.test.ts`. It opens and closes windows,
clears drafts and opens a browser tab. `RN_GPUI_TEST_HEADLESS=1` is enough for it on macOS.

On macOS, test WebSocket cleanup against a compiled native executable:

```sh
PASEO_GPUI_TEST_BINARY="/absolute/path/to/react-native-gpui-paseo-gpui" \
npx vitest run packages/app/gpui/websocket.native.test.ts --bail=1
```

This opens an isolated native window and uses a loopback peer for 128 rejected
handshakes, 128 server closes, and 128 client closes under a 256-descriptor limit.
It needs an active display and the GPUI npm dependencies, but no Paseo daemon.
Without the executable path it is skipped. Its bundle and logs stay in `.artifacts/gpui/`.

`audio-capture.native.test.ts` takes the same variable. On macOS it records from and plays to files, never a device.

### Runtime globals and the relay regression

V8 gives the app no web platform beyond the language: no `atob`, `btoa`,
`TextEncoder`, `TextDecoder` or `DOMException`, and React Native's `URL` is a stub
(its `hostname` is empty). Shared code reads all of them while it parses a
pairing link and opens a relay session. They are installed by `bootstrap.js`,
which `index.js` and every native fixture import first: `adapters/text-encoding.js`
before `adapters/web-globals.js`, because the URL implementation reads
`TextEncoder` while it loads. Add a missing global there, not behind a platform
check in `packages/app/src`.

`relay.native.test.ts` runs the real `HostRuntimeStore` inside the V8 binary.
It imports a pairing link, confirms the new host, completes the E2EE handshake
with a fake relay and daemon (protected and legacy endpoint security), sends an
encrypted `ping` and reads the `pong`, then boots a second store from the saved
registry and does it again. It needs the same executable and display as the
WebSocket test, and no daemon:

```sh
PASEO_GPUI_TEST_BINARY="/absolute/path/to/react-native-gpui-paseo-gpui" \
npx vitest run packages/app/gpui/relay.native.test.ts --bail=1
```

The first run bundles the whole app and takes several minutes. In tests in this
directory `ws` resolves to React Native's 6.x, which has no `isBinary` argument.
