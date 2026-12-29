# Paseo browser

The pages of the built-in browser in the GPUI app, on the system's WebKit.

| Directory | What it is                                  |
| --------- | ------------------------------------------- |
| `desktop` | The GPUI host, which the GPUI app autolinks |
| `src`     | The JavaScript bindings                     |

The browser pane shows them, through
[`index.gpui.tsx`](../app/src/desktop/browser/pane/index.gpui.tsx), and the HTML file preview,
through [`html-preview.gpui.tsx`](../app/src/file-panels/html-preview.gpui.tsx). Plugins show them
through [`HtmlFrame`](../app/src/html-frame/index.gpui.tsx) and
[`DocumentFrame`](../app/src/file-panels/document-frame/index.gpui.tsx). The app's gate is
[`host.gpui.ts`](../app/src/desktop/browser/host.gpui.ts).

Only macOS has pages. Elsewhere the module builds and does nothing.

## Pages

- `NativePaseoBrowser` owns the pages, by browser id. `PaseoBrowserPageView` only shows one. A page
  lives from `openPage` to `closePage`, whether a view shows it or not, and a view can mount before
  its page exists.
- A browser tab without a view stays in its window at its last size. Its hidden host pauses animation
  frames. Agent commands and screenshots temporarily show the host at zero opacity, without taking
  the keyboard. A transparent host alone makes every background tab animate at full speed.
  Plugin documents keep their own frame scheduling.
- A partition is a data store that lasts. Its name gives the store its identifier, so a renamed
  partition is an empty one.
- The app can give a partition cookies and `localStorage` before its first page loads, with
  `fill_partitions` in Rust. Only that page waits, and only for the cookies and its own site.
- `openPage` leaves a page that already uses the partition alone, and reports its state again. A
  remounted pane needs nothing else.
- Listen before you call `openPage`. The state arrives as an event and is not kept.
- `prefers-color-scheme` is the system's, as in Electron. The app gives its window the look of its own
  theme, so [`appearance.rs`](desktop/src/mac/appearance.rs) answers for the pages.

## Documents and frames of plugins

These pages have no browser id of the user's, keep nothing, and go with the view that opened them.

- `openFile` shows a local file: a PDF in WebKit's viewer, anything else without scripts. It cannot be
  navigated.
- `openFrame` runs HTML that nobody checked. The document has an opaque origin, so there are no cookies
  and no storage, and its policy is in the HTML that [`html-frame`](../app/src/html-frame) builds. A
  navigation, a popup or a download is refused and reported with `onFrameNavigation`.
- [`guest.js`](desktop/src/mac/guest.js) carries messages in a world of its own, so the page meets
  `window.parent.postMessage` and nothing of WebKit's. `postToFrame` and `onFrameMessage` take JSON text.
- A frame that cannot scroll in the direction of the wheel leaves the event to the list behind it. The
  page reports its room, because AppKit has to know before the page has seen the event.

## Automation

An agent's commands run in Electron's own
[`service.ts`](../desktop/src/features/browser-automation/service.ts), which the GPUI bundle includes.
[`pages.ts`](../app/src/desktop/browser/automation/pages.ts) answers in place of Electron's
`webContents`: it maps the commands of the Chrome DevTools Protocol that the service sends to this
module. A command that WebKit has nothing for is an error with its name.

- Input goes to the web view as `NSEvent`s that the system never sees, so the page trusts it and the
  person's pointer and keyboard stay where they are. During a command, `stand_in.rs` answers for the
  window, the input method and the drag, because WebKit asks each of them about the real state.
- `beginCommand` to `endCommand` is the time in which dialogs are answered and not shown.
- A page's console is heard from the first command on, because that takes a script in the page's own
  world. Pages that no agent uses are left as they are.

## Pages of a remote host

A page whose partition starts with `persist:paseo-browser-host-` belongs to the network of a remote
host. Electron's [`proxy-manager.ts`](../desktop/src/features/browser-proxy/internal/proxy-manager.ts)
runs the tunnel in the bundle, and `NativePaseoBrowserProxy` has its SOCKS5 ports. Such a page opens
only after `bindPartition`, and never connects without the proxy. Electron asks which process owns a
connection to the port; here the page gives a password.

macOS connects to `localhost`, `127.x.x.x` and `[::1]` itself, whatever the proxy settings say. So
these pages live at aliases, such as `paseo-loopback.localhost`:

| Where                         | What it does                                                                                  |
| ----------------------------- | --------------------------------------------------------------------------------------------- |
| `loopback.rs`                 | Has the names, and the content rules that redirect or block what a page asks of the real ones |
| `mac/remote.js`               | Gives the alias to what a rule cannot redirect, or would redirect too late                    |
| `Page::navigation_policy`     | Loads the alias where a page goes to a real name                                              |
| `http.rs`                     | Puts the real names in what plain HTTP servers get, and the aliases in what they answer       |
| `mac/page.rs`, `mac/guest.rs` | Tell the app only real names                                                                  |
| `mac/icon.rs`                 | Loads the tab's icon, which the app would load past the tunnel                                |

A page's own scripts see the alias in `location`, `origin` and `event.origin`. WebKit's features that
connect on their own are off in these pages: WebRTC, WebTransport, service workers and shared workers.
If a later WebKit has no switch for one of them, `bindPartition` fails and the pane says so.

No content rule may redirect a navigation that a page starts. WebKit ends the process of that page.

## Keys

The page hears every key first. What it does not prevent goes to the app if it starts a shortcut in
`setShortcutPrefixes`, and to the system's menu if not. Cmd+L and Cmd+R never reach the page. The
rules are Electron's
[`browser-keyboard/policy.ts`](../desktop/src/features/browser-keyboard/policy.ts); `policy.rs` has
those that Rust decides and `guest.js` those that the page decides.

A popup is a window of its own, so the app's shortcuts do not run in it. Cmd+R and Shift+Cmd+R reload
the popup if its page leaves them alone, and `commandPopup` does what the View menu says there.

## Private WebKit API

Each selector is checked before use, and without it the page goes on without the feature. The last two
have no substitute: without them there are no pages of remote hosts.

| Selector                                          | For                                                  |
| ------------------------------------------------- | ---------------------------------------------------- |
| `_wantsPopup`                                     | Telling a popup window from a new tab                |
| `_inspector`, `_setDeveloperExtrasEnabled:`       | The inspector button                                 |
| `_setDrawsBackground:`                            | The pane's color behind a page that has no color     |
| `_webView:requestGeolocationPermissionForOrigin…` | Refusing a page the location without asking          |
| `_webView:getContextMenuFromProposedMenu:…`       | Keeping the menu of an agent's right click away      |
| `_webView:runBeforeUnloadConfirmPanel…`           | Keeping a page that asks to stay                     |
| `_committedURL`                                   | The address of a page that stayed                    |
| `_tryClose`                                       | Asking a popup's page before its window closes       |
| `_close`                                          | Telling a popup's opener that it is closed           |
| `_webView:getWindowFrame…`, `…setWindowFrame:`    | Where a page thinks its window is, and moving popups |
| `_showWebView:`                                   | Telling a popup's first frame from those it asks for |
| `_doAfter…`                                       | Waiting until the page has seen its input            |
| `_setShouldSuppressFirstResponderChanges:`        | Leaving the keyboard where it is                     |
| `_resetSecureInputState`                          | Ending the secure input that a password field starts |
| `_setLayoutMode:`, `_setFixedLayoutSize:`         | Pictures of a page longer than its view              |
| `_setResourceLoadDelegate:`                       | The network log                                      |
| `_features`, `_setEnabled:forFeature:`            | Refusing clipboard reads, and what gets past a proxy |
| `_setActiveContentRuleListActionPatterns:`        | Rules that redirect                                  |

## Test

From the repository root, against the GPUI app's installed React Native GPUI:

```sh
npm run gpui:install
node packages/paseo-browser/scripts/test-desktop.mjs
```

The build needs what the [GPUI app](../app/gpui/README.md) needs. The unit tests hold the rules. For
the pages themselves, run these against a parity daemon:

| What                                                       | Checks                                                                                    |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| [`browser-` scenes](../app/gpui/parity/scenes/browser.mjs) | How the pane looks                                                                        |
| [`automation.mjs`](../app/gpui/parity/automation.mjs)      | Every command, in Electron and here. `compare` lists the answers that differ              |
| [`proxy.mjs`](../app/gpui/parity/proxy.mjs)                | The pages of a remote host, and which process made each connection that their servers got |

`proxy.mjs` also runs without a screen, with `RN_GPUI_TEST_HEADLESS=1`. A page loads and runs its
scripts there, but it has no window: it draws nothing and takes no input.
