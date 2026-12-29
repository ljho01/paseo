// Reads the paths of KaTeX's images.

/** The points of an SVG path that only has the commands KaTeX uses. */
export function readPath(data, [scaleX, scaleY, left, top] = [1, 1, 0, 0]) {
  const commands = [];
  let [x, y, startX, startY] = [0, 0, 0, 0];
  let control = null;
  const place = ([px, py]) => [px * scaleX + left, py * scaleY + top];
  for (const [, letter, rest] of data.matchAll(/([a-z])([^a-z]*)/gi)) {
    const numbers = (rest.match(/-?(?:\d+\.?\d*|\.\d+)/g) ?? []).map(Number);
    const name = letter.toLowerCase();
    if (name === "z") {
      commands.push(["Z"]);
      [x, y, control] = [startX, startY, null];
      continue;
    }
    const size = { m: 2, l: 2, h: 1, v: 1, c: 6, s: 4 }[name];
    // A browser stops at the first mistake.
    if (numbers.length === 0 || numbers.length % size !== 0) return commands;
    for (let index = 0; index < numbers.length; index += size) {
      const [fromX, fromY] = letter === name ? [x, y] : [0, 0];
      const at = numbers.slice(index, index + size);
      if (name === "h") {
        x = fromX + at[0];
      } else if (name === "v") {
        y = fromY + at[0];
      } else {
        const points = [];
        for (let i = 0; i < size; i += 2) points.push([fromX + at[i], fromY + at[i + 1]]);
        if (name === "s") points.unshift(control ? [2 * x - control[0], 2 * y - control[1]] : [x, y]);
        [x, y] = points.at(-1);
        if (points.length === 3) {
          commands.push(["C", ...points.map(place)]);
          control = points[1];
          continue;
        }
      }
      control = null;
      const isMove = name === "m" && index === 0;
      if (isMove) [startX, startY] = [x, y];
      commands.push([isMove ? "M" : "L", place([x, y])]);
    }
  }
  return commands;
}
