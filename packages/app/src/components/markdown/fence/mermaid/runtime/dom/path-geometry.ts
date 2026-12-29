import type { Box } from "./matrix";

interface Point {
  x: number;
  y: number;
}

/** A line or a cubic curve: the points after the first one. */
interface Segment {
  from: Point;
  points: [Point] | [Point, Point, Point];
}

const COMMAND = /([a-df-z])|([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)/gi;
const ARGUMENTS: Record<string, number> = { M: 2, L: 2, H: 1, V: 1, C: 6, S: 4, Q: 4, T: 2, A: 7 };

export class PathGeometry {
  private readonly segments: Segment[] = [];
  private readonly visited: Point[] = [];
  private lengths: number[] | null = null;

  constructor(data: string) {
    new PathReader(this.segments, this.visited).read(data);
  }

  bounds(): Box | null {
    // A path that only moves somewhere has nothing to bound.
    if (this.segments.length === 0) return null;
    const xs: number[] = [];
    const ys: number[] = [];
    for (const { from, points } of this.segments) {
      const last = points[points.length - 1];
      xs.push(from.x, last.x);
      ys.push(from.y, last.y);
      if (points.length === 1) continue;
      xs.push(...extrema(from.x, points[0].x, points[1].x, points[2].x));
      ys.push(...extrema(from.y, points[0].y, points[1].y, points[2].y));
    }
    const x = minimum(xs);
    const y = minimum(ys);
    return {
      x,
      y,
      width: -minimum(xs.map((v) => -v)) - x,
      height: -minimum(ys.map((v) => -v)) - y,
    };
  }

  totalLength(): number {
    return this.segmentLengths().reduce((sum, length) => sum + length, 0);
  }

  pointAt(distance: number): Point {
    let rest = Math.max(0, distance);
    const lengths = this.segmentLengths();
    for (const [index, segment] of this.segments.entries()) {
      if (rest <= lengths[index]) return pointOnSegment(segment, rest, lengths[index]);
      rest -= lengths[index];
    }
    const end = this.segments.at(-1)?.points.at(-1) ?? this.visited[0];
    return end ?? { x: 0, y: 0 };
  }

  private segmentLengths(): number[] {
    this.lengths ??= this.segments.map(segmentLength);
    return this.lengths;
  }
}

const minimum = (values: number[]) =>
  values.reduce((least, value) => Math.min(least, value), Infinity);

function cubic(from: number, b: number, c: number, to: number, t: number): number {
  const rest = 1 - t;
  return rest ** 3 * from + 3 * rest * rest * t * b + 3 * rest * t * t * c + t ** 3 * to;
}

function extrema(from: number, b: number, c: number, to: number): number[] {
  const quadratic = 3 * (to - 3 * c + 3 * b - from);
  const linear = 6 * (c - 2 * b + from);
  const constant = 3 * (b - from);
  const roots: number[] = [];
  if (Math.abs(quadratic) < 1e-9) {
    if (Math.abs(linear) > 1e-9) roots.push(-constant / linear);
  } else {
    const root = Math.sqrt(linear * linear - 4 * quadratic * constant);
    roots.push((-linear + root) / (2 * quadratic), (-linear - root) / (2 * quadratic));
  }
  return roots.filter((t) => t > 0 && t < 1).map((t) => cubic(from, b, c, to, t));
}

const STEPS = 64;

function onCurve(from: Point, points: [Point, Point, Point], t: number): Point {
  return {
    x: cubic(from.x, points[0].x, points[1].x, points[2].x, t),
    y: cubic(from.y, points[0].y, points[1].y, points[2].y, t),
  };
}

function segmentLength({ from, points }: Segment): number {
  if (points.length === 1) return Math.hypot(points[0].x - from.x, points[0].y - from.y);
  let length = 0;
  let previous = from;
  for (let step = 1; step <= STEPS; step += 1) {
    const point = onCurve(from, points, step / STEPS);
    length += Math.hypot(point.x - previous.x, point.y - previous.y);
    previous = point;
  }
  return length;
}

function pointOnSegment({ from, points }: Segment, distance: number, length: number): Point {
  if (points.length === 1) {
    const t = length === 0 ? 0 : distance / length;
    return { x: from.x + (points[0].x - from.x) * t, y: from.y + (points[0].y - from.y) * t };
  }
  let previous = from;
  let rest = distance;
  for (let step = 1; step <= STEPS; step += 1) {
    const point = onCurve(from, points, step / STEPS);
    const part = Math.hypot(point.x - previous.x, point.y - previous.y);
    if (rest <= part && part > 0) {
      const t = rest / part;
      return {
        x: previous.x + (point.x - previous.x) * t,
        y: previous.y + (point.y - previous.y) * t,
      };
    }
    rest -= part;
    previous = point;
  }
  return previous;
}

class PathReader {
  private current: Point = { x: 0, y: 0 };
  private start: Point = { x: 0, y: 0 };
  private control: Point | null = null;
  private previous = "";

  constructor(
    private readonly segments: Segment[],
    private readonly visited: Point[],
  ) {}

  read(data: string): void {
    let command = "";
    let values: number[] = [];
    for (const [text, letter] of data.matchAll(COMMAND)) {
      if (letter) {
        command = letter;
        values = [];
        if (letter.toUpperCase() === "Z") this.close();
        continue;
      }
      values.push(Number(text));
      if (values.length !== ARGUMENTS[command.toUpperCase()]) continue;
      this.run(command.toUpperCase(), command !== command.toUpperCase(), values);
      values = [];
      // Further pairs after a move draw lines.
      if (command === "M") command = "L";
      if (command === "m") command = "l";
    }
  }

  private run(command: string, relative: boolean, values: number[]): void {
    const { x, y } = relative ? this.current : { x: 0, y: 0 };
    const point = (index: number): Point => ({ x: x + values[index], y: y + values[index + 1] });
    switch (command) {
      case "M":
        this.current = point(0);
        this.start = this.current;
        this.visited.push(this.current);
        break;
      case "L":
        this.line(point(0));
        break;
      case "H":
        this.line({ x: x + values[0], y: this.current.y });
        break;
      case "V":
        this.line({ x: this.current.x, y: y + values[0] });
        break;
      case "C":
        this.curve(point(0), point(2), point(4));
        break;
      case "S":
        this.curve(this.reflected("CS"), point(0), point(2));
        break;
      case "Q":
        this.quadratic(point(0), point(2));
        break;
      case "T":
        this.quadratic(this.reflected("QT"), point(0));
        break;
      default:
        this.arc(values, point(5));
    }
    this.previous = command;
  }

  private close(): void {
    const { x, y } = this.start;
    if (x !== this.current.x || y !== this.current.y) this.line(this.start);
    this.previous = "Z";
  }

  private line(to: Point): void {
    this.segments.push({ from: this.current, points: [to] });
    this.current = to;
  }

  private curve(first: Point, second: Point, to: Point): void {
    this.segments.push({ from: this.current, points: [first, second, to] });
    this.control = second;
    this.current = to;
  }

  private quadratic(control: Point, to: Point): void {
    const { x, y } = this.current;
    const first = { x: x + ((control.x - x) * 2) / 3, y: y + ((control.y - y) * 2) / 3 };
    const second = {
      x: to.x + ((control.x - to.x) * 2) / 3,
      y: to.y + ((control.y - to.y) * 2) / 3,
    };
    this.curve(first, second, to);
    this.control = control;
  }

  private reflected(after: string): Point {
    if (!this.control || !after.includes(this.previous) || this.previous === "")
      return this.current;
    return {
      x: 2 * this.current.x - this.control.x,
      y: 2 * this.current.y - this.control.y,
    };
  }

  /** SVG 1.1, appendix F.6: from the end points to the center, then one curve per quarter. */
  private arc([rawX, rawY, rotation, large, sweep]: number[], to: Point): void {
    const from = this.current;
    let [rx, ry] = [Math.abs(rawX), Math.abs(rawY)];
    if (rx === 0 || ry === 0) return this.line(to);
    if (from.x === to.x && from.y === to.y) return;
    const angle = (rotation * Math.PI) / 180;
    const [sin, cos] = [Math.sin(angle), Math.cos(angle)];
    const [dx, dy] = [(from.x - to.x) / 2, (from.y - to.y) / 2];
    const [px, py] = [cos * dx + sin * dy, cos * dy - sin * dx];
    const excess = (px / rx) ** 2 + (py / ry) ** 2;
    if (excess > 1) {
      rx *= Math.sqrt(excess);
      ry *= Math.sqrt(excess);
    }
    const spread = (rx * py) ** 2 + (ry * px) ** 2;
    const factor =
      Math.sqrt(Math.max(0, ((rx * ry) ** 2 - spread) / spread)) * (large === sweep ? -1 : 1);
    const [qx, qy] = [(factor * rx * py) / ry, (-factor * ry * px) / rx];
    const center = {
      x: cos * qx - sin * qy + (from.x + to.x) / 2,
      y: sin * qx + cos * qy + (from.y + to.y) / 2,
    };
    const first = Math.atan2((py - qy) / ry, (px - qx) / rx);
    let turn = Math.atan2((-py - qy) / ry, (-px - qx) / rx) - first;
    if (sweep && turn < 0) turn += 2 * Math.PI;
    if (!sweep && turn > 0) turn -= 2 * Math.PI;
    const pieces = Math.max(1, Math.ceil(Math.abs(turn) / (Math.PI / 2) - 1e-9));
    const step = turn / pieces;
    const reach = (4 / 3) * Math.tan(step / 4);
    const place = (u: number, v: number): Point => ({
      x: center.x + cos * rx * u - sin * ry * v,
      y: center.y + sin * rx * u + cos * ry * v,
    });
    for (let piece = 0; piece < pieces; piece += 1) {
      const start = first + piece * step;
      const end = start + step;
      const [c1, s1, c2, s2] = [Math.cos(start), Math.sin(start), Math.cos(end), Math.sin(end)];
      this.curve(
        place(c1 - reach * s1, s1 + reach * c1),
        place(c2 + reach * s2, s2 - reach * c2),
        piece === pieces - 1 ? to : place(c2, s2),
      );
    }
  }
}
