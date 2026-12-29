import { TurboModuleRegistry, type CodegenTypes, type TurboModule } from "react-native";
/** What happens on a connection that `open_local_daemon_transport` opened. */
export interface TransportEvent {
  sessionId: string;
  /** "open", "message", "close" or "error". */
  kind: string;
  text: string | null;
  code: number | null;
  reason: string | null;
  error: string | null;
}
/** What another window has stored under a key that this one watches. */
export interface StoredValue {
  key: string;
  /** Null once it was removed. */
  value: string | null;
}
export interface Spec extends TurboModule {
  /** BCP 47 tags in the order of `navigator.languages`. */
  languages(): Array<string>;
  timezone(): string;
  sha256(text: string): string;
  randomBytes(length: number): Array<number>;
  /** The computer and this window as JSON, or null where the app has no desktop shell. */
  host(): string | null;
  /** Runs a command of `services/commands.rs`. Arguments and result are JSON. */
  invoke(command: string, args: string): Promise<string>;
  /** Adds a line to the app's log file. */
  log(level: string, message: string): void;
  /** Sends a message on an open connection. Messages leave in the order of the calls. */
  sendTransportText(sessionId: string, text: string): Promise<void>;
  sendTransportBinary(sessionId: string, bytes: ArrayBuffer): Promise<void>;
  readonly onTransportEvent: CodegenTypes.EventEmitter<TransportEvent>;
  /**
   * A binary message, in order with the events above. The first byte is the length of the session
   * ID, which comes next, because an event object cannot hold an ArrayBuffer.
   */
  readonly onTransportBytes: CodegenTypes.EventEmitter<ArrayBuffer>;
  /**
   * Stores the value of a key for `adapters/async-storage.js`, or removes the key for null.
   * Resolves when it is on disk. Changes happen in the order of the calls, those of all windows.
   */
  store(key: string, value: string | null): Promise<void>;
  clearStorage(): Promise<void>;
  /** Sends `onStorageChanged` when another window stores something else under the key. */
  watchStorage(key: string): void;
  readonly onStorageChanged: CodegenTypes.EventEmitter<StoredValue>;
  /**
   * From now on the app sends `onWillQuit` before it ends or this window closes, and waits a moment
   * for `readyToQuit`.
   */
  waitForSavingOnQuit(): void;
  readonly onWillQuit: CodegenTypes.EventEmitter<void>;
  /** Everything that must outlast the window is saved. */
  readyToQuit(): void;
  /** The app ends once the daemon it launched has stopped. */
  readonly onQuitting: CodegenTypes.EventEmitter<void>;
  /** The download of an app update as JSON, or `null` in JSON when none runs any more. */
  readonly onUpdateProgress: CodegenTypes.EventEmitter<string>;
}
export default TurboModuleRegistry.getEnforcing<Spec>("PaseoDesktop");
