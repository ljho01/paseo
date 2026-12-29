// Loaded into the main process of Electron, and by NODE_OPTIONS into every Node process that the
// GPUI app starts. An app that finds no daemon starts one of its own, and that one would install its
// skills under HOME, listen on the port of the person's own daemon and call the relay. This gives it
// what daemon.mjs gives the fixture's.
const childProcess = require("node:child_process");
const { syncBuiltinESMExports } = require("node:module");

const { PARITY_USER_HOME: HOME, PARITY_LISTEN: PASEO_LISTEN } = process.env;
if (!HOME) throw new Error("home-guard.cjs needs PARITY_USER_HOME");
const guarded = {
  HOME,
  PASEO_LISTEN,
  PASEO_RELAY_ENABLED: "0",
  PASEO_DICTATION_ENABLED: "0",
  PASEO_VOICE_MODE_ENABLED: "0",
};
const isPaseo = (argument) => /\/packages\/(server|cli)\//.test(argument);

if (isPaseo(process.argv[1] ?? "")) Object.assign(process.env, guarded);

// Electron drops NODE_OPTIONS for what it runs as Node, so this reaches those.
for (const name of ["spawn", "spawnSync", "execFile", "execFileSync"]) {
  const original = childProcess[name];
  function guard(file, args, options, ...rest) {
    if (![file, ...(Array.isArray(args) ? args : [])].some(isPaseo)) {
      return original.call(this, file, args, options, ...rest);
    }
    const env = { ...(options?.env ?? process.env), ...guarded };
    return original.call(this, file, args, { ...options, env }, ...rest);
  }
  // execFile has a promise form of its own.
  childProcess[name] = Object.defineProperties(guard, Object.getOwnPropertyDescriptors(original));
}
syncBuiltinESMExports();
