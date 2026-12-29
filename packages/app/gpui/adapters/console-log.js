// The app log file has the console output, as the Electron app's does.
import Desktop from "../desktop/src/NativePaseoDesktop";
import { copyConsole } from "./console-log-ops";

copyConsole(console, (level, message) => Desktop.log(level, message));
