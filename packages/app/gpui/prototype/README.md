# macOS GPUI workspace experiment

This is a source snapshot built on [Paseo `acc4882f1`](https://github.com/getpaseo/paseo/commit/acc4882f137c4b553e4893948915149c5e8e35f0), not a release or a replacement for upstream `main`. Some of this work may now overlap newer upstream changes. Start with the parts you care about rather than trying to merge this branch.

![Mock agent streaming while an answer stays focused](stream.gif)

The recording uses a scripted provider and an isolated workspace. The commands and test results shown in the transcript are mock events, not results of a real build.

## Code map

- [Stream viewport](../../src/agent-stream/strategy-gpui.tsx): keep a live row mounted as it moves into history. The native scroll view follows the tail while the user is there and yields when they read earlier messages.
- [Markdown](../../../react-native-enriched-markdown/desktop/src) and [Mermaid](../../../paseo-mermaid): selection, copying source, code blocks, math and diagram rendering. Mermaid uses a JS runtime to lay out the diagram, not a browser tab.
- [Terminal](../../../paseo-ghostty-terminal), [editor](../../../paseo-code-editor) and [diff viewer](../../../paseo-diff-view): native surfaces behind shared React Native components.
- [Browser](../../../paseo-browser/desktop/src/mac/frame.rs): WebKit owns the pages. A tab can keep a page without keeping its foreground animation workload. Commands and captures can wake a parked page. HTML-backed plugin content also uses WebKit, not a DOM emulation for the app.
- [Selection and annotations](../../src/plugins/annotations): a compatibility experiment for a particular client bundle. The adapter depends on its source shape. No installed plugin bundle is included.
- [QA fixtures](../parity) and [desktop services](../desktop/src/services). The conditionally packaged daemon and profile import paths are **not** recommendations for upstream release policy.

## Renderer dependencies

The app uses changes in three other repositories. The [patches](patches) hold every change to them, not whole checkouts. That includes docs, examples, the test client and two modules that this app does not load, `unistyles` and `webauthn`. Each patch was checked by applying it to its base and comparing the resulting Git tree. The original licenses are alongside the patches; keep the original notices in the checkouts. No dependency repositories or upstream workflows need to be modified.

| Repository                                                                         | Base revision                              |
| ---------------------------------------------------------------------------------- | ------------------------------------------ |
| [react-native-gpui](https://github.com/getpaseo/react-native-gpui)                 | `fae026278f3ea1a075da299a9b07c57eee8e64fa` |
| [react-native-gpui-modules](https://github.com/getpaseo/react-native-gpui-modules) | `7bbed23732628f94b3b6d52d6dd72486faacf20a` |
| [gpui-fast](https://github.com/getpaseo/gpui-fast)                                 | `ce2e17b218100dfa9b1b923852aacf05f24963a9` |

## Reconstructing the development setup

Use a disposable clone and a separate test account or VM. **Do not run this snapshot against your regular Paseo home.** The daemon at this revision can migrate workspace data that an older installed app cannot reopen. Keep `HOME`, `PASEO_HOME` and `RN_GPUI_APP_DATA_DIR` isolated and use an unused loopback port. Never package this as a released build to test it. The locally installed trial used the matching released daemon separately. The scripts for that are [below](#packaging-scripts). No installed payload, signing credentials or user profiles are included here.

The following describes the development layout on Apple silicon. The prototype ran with Node 22 and Rust 1.99.1. See [the target README](../README.md) for the toolchain and platform dependencies. You also need `rsync` and Boost headers. A clean build of this exported layout has **not** been verified.

1. From the snapshot root, run `npm ci`, `npm run build:server` and `npm run gpui:install`. Generate the omitted Mermaid bundle with `npm run build:mermaid-runtime --workspace=packages/app`.
2. In a fresh sibling directory named `forks`, check out the three repositories at the exact commits above. Run `git apply --check` and then `git apply` on each matching patch from this folder, in the corresponding checkout.
3. Overlay the patched packages after `gpui:install` (that step replaces the installed packages). From the snapshot root:

```bash
set -eu
installed=packages/app/gpui/node_modules/@react-native-gpui
for target in "$installed"/*/; do
  name=$(basename "$target")
  src=../forks/react-native-gpui-modules/modules/$name
  if [ ! -d "$src" ]; then src=../forks/react-native-gpui/packages/$name; fi
  test -d "$src"
  rsync -rcl --exclude node_modules --exclude package.json --exclude target \
    --exclude '*.test.*' --exclude tests --exclude tsconfig.json "$src/" "$target"
done
```

4. In this disposable checkout only, put the following in a fresh `.cargo/config.toml` at the snapshot root. Cargo resolves these paths relative to the directory containing `.cargo`.

```toml
[patch."https://github.com/getpaseo/gpui-fast"]
gpui = { path = "../forks/gpui-fast/crates/gpui" }
gpui_platform = { path = "../forks/gpui-fast/crates/gpui_platform" }
http_client = { path = "../forks/gpui-fast/crates/http_client" }

[patch.crates-io]
gpui = { path = "../forks/gpui-fast/crates/gpui" }
gpui_platform = { path = "../forks/gpui-fast/crates/gpui_platform" }
```

5. Build without launching: `EXPO_PUBLIC_LOCAL_DAEMON=127.0.0.1:6794 npm run build:gpui`. Use a free fixture endpoint instead if necessary. This is intended for code review and experimentation, not installation.

## Packaging scripts

[tools](tools) holds the scripts that built and installed the local trial on one Apple silicon Mac. They are here for reference and are not a release process: the result is signed ad hoc and does not update itself.

They expect one folder with this snapshot as `app/`, the patched renderer checkouts in `forks/` and a copy of `tools/`. Copy `tools/cargo-config.toml` to `.cargo/config.toml` in that folder, in place of the file from step 4.

- `sync-forks.sh` is step 3 as a script, and `build.sh` makes a development build.
- `lane.sh` makes a separate copy of the whole folder, so that packaging does not disturb a development build. It uses APFS clones and Git worktrees.
- `package.sh server`, then `package.sh release`, make the app. It takes the Node of [fnm](https://github.com/Schniz/fnm) unless `PASEO_PACKAGE_NODE` names another. That must be the official nodejs.org build of the version in `desktop/release.json`, in its unpacked folder. The app appears in `build/package.noindex` only after every check passed.
- `released-daemon.mjs` is a part of `package.sh release`. It replaces the daemon of this snapshot with the one of the Paseo in `/Applications`, which must have the same version number. Without it, the first start would migrate `~/.paseo` and the installed Paseo could no longer open it. This was only used with Paseo 0.22.4.
- `release-smoke.mjs` starts a copy of the result with its own home folder and port. Run it before anything touches your own data.
- `install-files.sh` updates an app that is already in `/Applications`, keeps the old one and puts it back when a check fails. It refuses when more than the program, the JavaScript bundle and the icons differ, for example after the installed Paseo and so the daemon changed. In that case, and for the first install, quit the app, make sure its daemon has ended, and copy the new app there yourself.

After the machine paths were taken out, the daemon, smoke and install scripts were run on copies of the packaged app, and the others with stand-in commands. A full package has not been built again with these versions.

The macOS test runs covered selected workflows, not complete visual parity. Intermittent blank browser tabs, missed input, and a disappearing question body during streaming were reported. I could not reliably reproduce all three or verify them as fixed. Linux, Windows and mobile were not validated for this snapshot.
