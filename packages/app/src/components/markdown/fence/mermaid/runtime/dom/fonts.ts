import type { ComputedStyle } from "./computed-style";

export interface TextMeasure {
  /** At the size asked for, not rounded. */
  ascent: number;
  descent: number;
  xHeight: number;
  /** Where the caret is before each UTF-16 unit, and after the last one. */
  offsets: ArrayLike<number>;
}

/** What the engine asks its host about text, so that a label is as wide as it is drawn. */
export interface TextHost {
  /** How many device pixels a CSS pixel has. */
  readonly pixelRatio: number;
  measureText(
    text: string,
    families: string,
    size: number,
    weight: number,
    italic: boolean,
  ): TextMeasure;
  /**
   * What the glyphs have between two distances below the baseline: the left and the right end of
   * one after the other, from where the text starts.
   */
  inkBetween(
    text: string,
    families: string,
    size: number,
    weight: number,
    italic: boolean,
    top: number,
    bottom: number,
  ): ArrayLike<number>;
  /** The UTF-16 offsets a line may be broken at. */
  lineBreaks(text: string): ArrayLike<number>;
}

let host: TextHost | null = null;
const measured = new Map<string, TextMeasure>();

export function setTextHost(next: TextHost): void {
  host = next;
  measured.clear();
}

export function textHost(): TextHost {
  if (!host) throw new Error("There is nothing to measure text with");
  return host;
}

/** Chrome lays out in 64ths of a device pixel. */
const LAYOUT_UNIT = 64;

export const floorToUnit = (value: number, scale: number) =>
  Math.floor(value * scale * LAYOUT_UNIT + 1e-3) / (scale * LAYOUT_UNIT);
export const roundToUnit = (value: number, scale: number) =>
  Math.round(value * scale * LAYOUT_UNIT) / (scale * LAYOUT_UNIT);
const ceilToUnit = (value: number, scale: number) =>
  Math.ceil(value * scale * LAYOUT_UNIT - 1e-3) / (scale * LAYOUT_UNIT);

export interface FontMetrics {
  ascent: number;
  descent: number;
  xHeight: number;
}

/** The font of a style, drawn `scale` times as large as its size says. */
export class SizedFont {
  readonly families: string;
  readonly size: number;
  readonly weight: number;
  readonly italic: boolean;

  constructor(
    style: ComputedStyle,
    private readonly scale: number,
  ) {
    this.families = style.get("font-family");
    this.size = style.fontSize;
    this.weight = style.fontWeight;
    this.italic = /^(?:italic|oblique)/.test(style.get("font-style"));
  }

  /** Chrome rounds both to whole device pixels. */
  get metrics(): FontMetrics {
    const { ascent, descent, xHeight } = this.measure("");
    return {
      ascent: Math.round(ascent) / this.scale,
      descent: Math.round(descent) / this.scale,
      xHeight: xHeight / this.scale,
    };
  }

  width(text: string): number {
    const { offsets } = this.measure(text);
    return ceilToUnit(offsets[text.length] / this.scale, this.scale);
  }

  offsets(text: string): number[] {
    return Array.from(this.measure(text).offsets, (offset) => offset / this.scale);
  }

  /** The left and the right end of the ink of each glyph between `top` and `bottom`. */
  inkBetween(text: string, top: number, bottom: number): [left: number, right: number][] {
    const { families, size, weight, italic, scale } = this;
    const band = [top * scale, bottom * scale] as const;
    const ends = textHost().inkBetween(text, families, size * scale, weight, italic, ...band);
    return Array.from({ length: ends.length / 2 }, (_, index) => [
      ends[2 * index] / scale,
      ends[2 * index + 1] / scale,
    ]);
  }

  private measure(text: string): TextMeasure {
    const size = this.size * this.scale;
    const key = `${this.families}|${size}|${this.weight}|${this.italic}|${text}`;
    let result = measured.get(key);
    if (!result) {
      if (measured.size > 4_000) measured.clear();
      result = textHost().measureText(text, this.families, size, this.weight, this.italic);
      measured.set(key, result);
    }
    return result;
  }
}
