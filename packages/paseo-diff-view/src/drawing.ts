/**
 * What a `DiffView` paints. Lengths are in points and positions are in the document, from its top
 * left corner. Colors are 0xAARRGGBB. Offsets into text count UTF-16 units.
 */
export interface DiffDrawing {
  /** The width the document was laid out for. */
  width: number;
  lineHeight: number;
  /** Font families are CSS font lists. */
  code: { family: string; size: number };
  header: { family: string; size: number; statSize: number };
  colors: DrawingColors;
  /** Every file, from top to bottom. */
  files: DrawingFile[];
  /** The rows around the viewport, from top to bottom. Rows left out are not painted. */
  rows: DrawingRow[];
}

export interface DrawingColors {
  surface: number;
  headerSurface: number;
  headerActiveSurface: number;
  headerBorder: number;
  border: number;
  foreground: number;
  foregroundMuted: number;
  added: number;
  deleted: number;
  modified: number;
  selection: number;
}

export interface DrawingFile {
  path: string;
  name: string;
  directory: string;
  additions: string;
  deletions: string;
  change: "added" | "deleted" | "modified";
  top: number;
  bottom: number;
  headerHeight: number;
  collapsed: boolean;
  gutterWidth: number;
  /** How wide the file's rows would have to be to show its longest line. */
  contentWidth: number;
  /** Where to start scrolled sideways, when the view does not show the file yet. */
  offset: number;
}

export interface DrawingRow {
  /** The index of its file. */
  file: number;
  top: number;
  /** Its text, and then `reviewHeight` of empty space. */
  height: number;
  reviewHeight: number;
  /** Side by side cells, of equal width. `null` is a side without a line. */
  cells: (DrawingCell | null)[];
  /** Shown instead of cells, for a file without lines. */
  status?: string;
}

export interface DrawingCell {
  background: number;
  number?: string;
  numberColor: number;
  /** One for each visual line. */
  fragments: DrawingFragment[];
}

export interface DrawingFragment {
  text: string;
  /** Pairs of a length and the color of that much text. */
  colors: number[];
  /**
   * Pairs of an offset and its x position. The text is shaped in pieces that end there, so that a
   * very long line shapes only what shows. They have to be the pieces it was measured in.
   */
  seams?: number[];
}
