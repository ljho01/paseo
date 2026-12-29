// Loaded into Electron's main process before the app: its windows draw as usual, but nobody sees
// them, they let clicks through, and they never take the focus from the person at the computer.
// Nobody hears them either: Chromium's stand-ins replace the speakers and the microphone.
const { app, BrowserWindow } = require("electron");

app.commandLine.appendSwitch("disable-backgrounding-occluded-windows");
app.commandLine.appendSwitch("disable-renderer-backgrounding");
for (const name of ["mute-audio", "disable-audio-output", "disable-audio-input"]) {
  app.commandLine.appendSwitch(name);
}
// With the displays asleep macOS reports one pixel per point, and the pictures would be half as large.
app.commandLine.appendSwitch("force-device-scale-factor", "2");
if (process.platform === "darwin") app.setActivationPolicy("accessory");

const showInactive = BrowserWindow.prototype.showInactive;
BrowserWindow.prototype.show = function show() {
  this.setOpacity(0);
  this.setIgnoreMouseEvents(true);
  showInactive.call(this);
};
BrowserWindow.prototype.showInactive = BrowserWindow.prototype.show;
BrowserWindow.prototype.focus = () => {};
BrowserWindow.prototype.moveTop = () => {};
app.focus = () => {};
