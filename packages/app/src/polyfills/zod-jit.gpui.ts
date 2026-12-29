// GPUI runs V8, as browsers and Electron do, so Zod's compiled parsers stay. See zod-jit.native.ts.
export function configureZodJit(): void {}
