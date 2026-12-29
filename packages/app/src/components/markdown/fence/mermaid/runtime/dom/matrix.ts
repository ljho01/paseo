/** An affine transform: x' = a·x + c·y + e, y' = b·x + d·y + f. */
export type Matrix = readonly [a: number, b: number, c: number, d: number, e: number, f: number];

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const IDENTITY: Matrix = [1, 0, 0, 1, 0, 0];

/** The transform that applies `inner` first. */
export function multiply(outer: Matrix, inner: Matrix): Matrix {
  const [a, b, c, d, e, f] = outer;
  return [
    a * inner[0] + c * inner[1],
    b * inner[0] + d * inner[1],
    a * inner[2] + c * inner[3],
    b * inner[2] + d * inner[3],
    a * inner[4] + c * inner[5] + e,
    b * inner[4] + d * inner[5] + f,
  ];
}

export const translation = (x: number, y: number): Matrix => [1, 0, 0, 1, x, y];

export function transformBox([a, b, c, d, e, f]: Matrix, box: Box): Box {
  const xs = [box.x, box.x + box.width];
  const ys = [box.y, box.y + box.height];
  const cornersX = xs.flatMap((x) => ys.map((y) => a * x + c * y + e));
  const cornersY = xs.flatMap((x) => ys.map((y) => b * x + d * y + f));
  const x = Math.min(...cornersX);
  const y = Math.min(...cornersY);
  return { x, y, width: Math.max(...cornersX) - x, height: Math.max(...cornersY) - y };
}

export function uniteBoxes(boxes: Box[]): Box | null {
  if (boxes.length === 0) return null;
  let left = Infinity;
  let top = Infinity;
  let right = -Infinity;
  let bottom = -Infinity;
  for (const box of boxes) {
    left = Math.min(left, box.x);
    top = Math.min(top, box.y);
    right = Math.max(right, box.x + box.width);
    bottom = Math.max(bottom, box.y + box.height);
  }
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** How much larger a transform draws, which is what a font is sized for. */
export function scaleOf([a, b, c, d]: Matrix): number {
  return Math.sqrt((a * a + b * b + c * c + d * d) / 2);
}

const FUNCTION = /([a-z]+)\s*\(([^)]*)\)/gi;

/** Reads the `transform` attribute, and the functions of the property that have the same names. */
export function parseTransform(text: string): Matrix {
  let matrix = IDENTITY;
  for (const [, name, list] of text.matchAll(FUNCTION)) {
    const values = list.match(/[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/gi)?.map(Number) ?? [];
    matrix = multiply(matrix, transformFunction(name.toLowerCase(), values));
  }
  return matrix;
}

function transformFunction(name: string, values: number[]): Matrix {
  const [first = 0, second, third] = values;
  switch (name) {
    case "matrix":
      return values.length === 6 ? (values as unknown as Matrix) : IDENTITY;
    case "translate":
      return translation(first, second ?? 0);
    case "translatex":
      return translation(first, 0);
    case "translatey":
      return translation(0, first);
    case "scale":
      return [first, 0, 0, second ?? first, 0, 0];
    case "scalex":
      return [first, 0, 0, 1, 0, 0];
    case "scaley":
      return [1, 0, 0, first, 0, 0];
    case "rotate": {
      const radians = (first * Math.PI) / 180;
      const [sin, cos] = [Math.sin(radians), Math.cos(radians)];
      const turn: Matrix = [cos, sin, -sin, cos, 0, 0];
      if (second === undefined) return turn;
      const [x, y] = [second, third ?? 0];
      return multiply(multiply(translation(x, y), turn), translation(-x, -y));
    }
    case "skewx":
      return [1, 0, Math.tan((first * Math.PI) / 180), 1, 0, 0];
    case "skewy":
      return [1, Math.tan((first * Math.PI) / 180), 0, 1, 0, 0];
    default:
      return IDENTITY;
  }
}
