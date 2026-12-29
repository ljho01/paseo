import type { CodegenTypes, TurboModule } from "react-native";
import { TurboModuleRegistry } from "react-native";

export interface ProxyConnection {
  connection: number;
  /** The port that it came to. */
  port: number;
  /** The port that it came from. */
  peerPort: number;
}

export interface ProxyReference {
  connection: number;
}

export interface ProxyProgress {
  connection: number;
  bytes: number;
}

/**
 * The sockets of the SOCKS5 ports through which the pages of remote hosts reach the network. A
 * port reports only connections that gave its password, which pages of `bindPartition` do, and
 * goes on as if it had asked for none.
 */
export interface Spec extends TurboModule {
  /** Opens a port of this computer. */
  listen(): Promise<number>;
  /** Closes the port and its connections. */
  close(port: number): void;
  write(connection: number, bytes: ArrayBuffer): void;
  /** Whether `onBytes` goes on. Bytes that are on their way still arrive. */
  setReading(connection: number, reading: boolean): void;
  /** Closes the way to the page once it has all that was written. */
  end(connection: number): void;
  closeConnection(connection: number): void;
  readonly onConnection: CodegenTypes.EventEmitter<ProxyConnection>;
  /** The number of the connection in four bytes, the lowest first, and then what it sent. */
  readonly onBytes: CodegenTypes.EventEmitter<ArrayBuffer>;
  /** The page has taken all that was written: `bytes` since the last time. */
  readonly onDrained: CodegenTypes.EventEmitter<ProxyProgress>;
  /** The page sends no more. */
  readonly onEnded: CodegenTypes.EventEmitter<ProxyReference>;
  readonly onClosed: CodegenTypes.EventEmitter<ProxyReference>;
}

export default TurboModuleRegistry.getEnforcing<Spec>("NativePaseoBrowserProxy");
