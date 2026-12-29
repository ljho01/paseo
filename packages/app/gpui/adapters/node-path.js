// The part of Node's POSIX paths that the app uses.
function normalize(path) {
  const parts = [];
  for (const part of path.split("/")) {
    if (part === "..") parts.pop();
    else if (part !== "" && part !== ".") parts.push(part);
  }
  return parts;
}

export function isAbsolute(path) {
  return path.startsWith("/");
}

/** Takes absolute paths to start from: a GPUI app has no folder that it runs in. */
export function resolve(...paths) {
  const first = paths.findLastIndex(isAbsolute);
  if (first === -1) throw new Error(`Not an absolute path: ${paths.join("/")}`);
  return `/${normalize(paths.slice(first).join("/")).join("/")}`;
}

export function relative(from, to) {
  const [source, target] = [normalize(resolve(from)), normalize(resolve(to))];
  let shared = 0;
  while (shared < source.length && source[shared] === target[shared]) shared++;
  return [...source.slice(shared).fill(".."), ...target.slice(shared)].join("/");
}
