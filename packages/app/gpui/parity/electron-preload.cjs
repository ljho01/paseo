const path = require("node:path");

// Loaded before the desktop app: AppKit reads its defaults from the command
// line, where the app would take them for a command of its CLI.
const start = process.argv.indexOf("-r");
process.argv.splice(start, 2);
process.argv.splice(process.argv.indexOf("-AppleShowScrollBars"), 2);

// Loaded for what it does to child_process.
// oxlint-disable-next-line import/no-unassigned-import
require("./home-guard.cjs");

// The app's log otherwise goes to ~/Library/Logs/Paseo, the one of the person's own Paseo.
const logs = path.join(process.env.PASEO_ELECTRON_USER_DATA_DIR, "logs");
require("electron-log/main").transports.file.resolvePathFn = ({ fileName }) =>
  path.join(logs, fileName);

// A native dialog of the hidden window would still show on the screen, so every one of them
// answers as if the person had cancelled it. A link or a file would open in the person's own apps.
if (process.env.PARITY_ELECTRON_VISIBLE !== "1") {
  const { dialog, Menu, Notification, shell } = require("electron");
  shell.openExternal = async () => {};
  shell.openPath = async () => "";
  shell.showItemInFolder = () => {};
  Notification.prototype.show = function show() {
    this.emit("show");
  };
  dialog.showMessageBox = async (...args) => ({
    response: args.at(-1)?.cancelId ?? 0,
    checkboxChecked: false,
  });
  dialog.showOpenDialog = async () => ({ canceled: true, filePaths: [] });
  dialog.showSaveDialog = async () => ({ canceled: true, filePath: "" });
  // An open menu also stops the app until someone closes it.
  Menu.prototype.popup = function popup(options) {
    options?.callback?.();
  };
}
