import { TurboModuleRegistry, type TurboModule } from "react-native";
/** Raw DEFLATE (RFC 1951), off the JavaScript thread. */
export interface Spec extends TurboModule {
  deflateRaw(input: ArrayBuffer): Promise<ArrayBuffer>;
  /** Rejects malformed or cut-off input, and output of more than `maxOutputBytes`. */
  inflateRaw(input: ArrayBuffer, maxOutputBytes: number): Promise<ArrayBuffer>;
}
export default TurboModuleRegistry.getEnforcing<Spec>("PaseoCompression");
