//! Inline images. Their own pixels are logical ones, as in Paseo's other
//! terminals, so an image is as big on every display.

use gpui::{point, px, size, Bounds, Corners, Pixels, Size, Window};
use paseo_ghostty_vt::{CellSize, ImageLayer, Placement};

use super::draw::Grid;
use super::metrics::Metrics;
use super::Prepared;
use crate::screen::TileRun;

impl Metrics {
    /// A cell as the terminal measures images against.
    pub fn image_cell(&self) -> CellSize {
        CellSize {
            width: f32::from(self.cell_width).max(1.),
            height: f32::from(self.line_height).max(1.),
            scale: self.scale,
        }
    }
}

impl Prepared {
    pub(super) fn paint_images(&self, grid: &Grid, layer: ImageLayer, window: &mut Window) {
        let measured = self.screen.viewport.cell;
        for image in self.screen.images.iter() {
            let placement = &image.placement;
            if placement.layer != layer {
                continue;
            }
            let area = grid.image(placement, measured);
            let whole = uncropped(area, placement, image.picture.size(0).map(|it| it.0 as f32));
            // Fails only for an image that the graphics card has no room for; leave
            // the rest of the frame.
            let _ = window.paint_image(
                area,
                whole,
                Corners::default(),
                image.picture.clone(),
                0,
                false,
            );
        }
    }

    /// Draws the images that are in cells, each cell with its part.
    pub(super) fn paint_tiles(&self, grid: &Grid, window: &mut Window) {
        for (line, row) in self.screen.rows.iter().enumerate() {
            for run in row.tiles() {
                let Some(image) = self.screen.tiled_image(run.first) else {
                    continue;
                };
                let size = image.picture.size(0).map(|length| length.0 as f32);
                let (area, whole) = grid.tiles(run, line, image.tile, size);
                // Fails as above.
                let _ = window.paint_image(
                    area,
                    whole,
                    Corners::default(),
                    image.picture.clone(),
                    0,
                    false,
                );
            }
        }
    }
}

impl Grid<'_> {
    /// Where a run of tiles goes, and where all of its image would. `tile` and
    /// `size` are what a tile and the image have in its own pixels.
    fn tiles(
        &self,
        run: &TileRun,
        line: usize,
        tile: (f32, f32),
        size: Size<f32>,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let cell = gpui::size(self.metrics.cell_width, self.metrics.line_height);
        let corner = |column: f32, row: f32| point(cell.width * column, cell.height * row);
        let start = corner(f32::from(run.columns.start), line as f32);
        let end = corner(f32::from(run.columns.end), line as f32 + 1.);
        // On a whole pixel, which keeps an image sharp.
        let origin = start - corner(run.first.column as f32, run.first.row as f32);
        let origin = origin.map(|length| length.floor());
        let extent = point(
            cell.width * (size.width / tile.0),
            cell.height * (size.height / tile.1),
        );
        let whole = Bounds::from_corners(origin, origin + extent);
        // The first tile starts where the image does.
        let start = point(
            if run.first.column == 0 {
                origin.x
            } else {
                start.x
            },
            if run.first.row == 0 {
                origin.y
            } else {
                start.y
            },
        );
        let area = Bounds::from_corners(start, end).intersect(&whole);
        (area + self.origin, whole + self.origin)
    }

    /// Where an image goes. `measured` is the cell that it was placed by, which is
    /// not quite the one there is.
    fn image(&self, placement: &Placement, measured: (u32, u32)) -> Bounds<Pixels> {
        let cell = size(self.metrics.cell_width, self.metrics.line_height);
        let corner = point(
            self.origin.x + cell.width * placement.column as f32,
            self.origin.y + cell.height * placement.row as f32,
        );
        let offset = |x: f32, y: f32| {
            corner
                + point(
                    px(placement.offset.0 as f32 * x),
                    px(placement.offset.1 as f32 * y),
                )
        };
        if placement.size == placement.source_size {
            let (width, height) = placement.size;
            let size = size(px(width as f32), px(height as f32));
            return Bounds::new(offset(1., 1.), size);
        }

        // Given columns, rows or both. As in Paseo's web terminal it fills whole
        // cells, also along the side that its shape decides.
        let ratio = |cell: Pixels, measured: u32| f32::from(cell) / measured.max(1) as f32;
        let origin = offset(
            ratio(cell.width, measured.0),
            ratio(cell.height, measured.1),
        );
        let end = corner
            + point(
                cell.width * placement.columns as f32,
                cell.height * placement.rows as f32,
            );
        Bounds::from_corners(origin, end)
    }
}

/// Where all of a picture would go if `area` shows the part that `placement`
/// crops it to.
fn uncropped(area: Bounds<Pixels>, placement: &Placement, picture: Size<f32>) -> Bounds<Pixels> {
    let (x, y) = placement.source_origin;
    let (width, height) = placement.source_size;
    let across = area.size.width / width.max(1) as f32;
    let down = area.size.height / height.max(1) as f32;
    Bounds::new(
        area.origin - point(across * x as f32, down * y as f32),
        size(across * picture.width, down * picture.height),
    )
}

#[cfg(test)]
mod tests {
    use gpui::font;
    use paseo_ghostty_vt::{Palette, Terminal, TerminalOptions, Tile};

    use super::*;
    use crate::session::tests::options;

    /// Cells of 7.5 by 16.5, 80 by 24 of them, at 10, 20.
    fn metrics() -> Metrics {
        Metrics {
            font: font("Menlo"),
            font_size: px(13.),
            cell_width: px(7.5),
            line_height: px(16.5),
            baseline: px(13.),
            scale: 2.,
        }
    }

    /// Where an image of 60 by 30 goes, as x, y, width and height, with the cell
    /// it starts in at 0, 0.
    fn placed(control: &str) -> [f32; 4] {
        let metrics = metrics();
        let cell = metrics.image_cell();
        let measured = cell.whole();
        let mut terminal = Terminal::new(TerminalOptions {
            palette: Palette::default(),
            ..options()
        })
        .unwrap();
        terminal.set_cell_size(cell).unwrap();
        let pixels = "AAAA".repeat(60 * 30);
        let image = format!("\x1b[2;3H\x1b_Ga=T,f=24,s=60,v=30,q=2,{control};{pixels}\x1b\\");
        terminal.write(image.as_bytes());
        let placement = terminal.frame().unwrap().images().remove(0);

        let grid = Grid {
            origin: point(px(10.), px(20.)),
            metrics: &metrics,
        };
        let bounds = grid.image(&placement, measured);
        let corner = bounds.origin - grid.origin - point(px(15.), px(16.5));
        [corner.x, corner.y, bounds.size.width, bounds.size.height].map(f32::from)
    }

    #[test]
    fn cells_are_measured_in_whole_pixels() {
        assert_eq!(metrics().image_cell().whole(), (8, 16));
    }

    #[test]
    fn an_image_has_its_own_size_unless_it_is_given_cells() {
        assert_eq!(placed("i=1"), [0., 0., 60., 30.]);
        assert_eq!(placed("i=1,X=3,Y=5"), [3., 5., 60., 30.]);
        assert_eq!(placed("i=1,c=4,r=4"), [0., 0., 30., 66.]);
    }

    #[test]
    fn an_image_given_one_side_fills_the_cells_that_its_shape_needs() {
        assert_eq!(placed("i=1,c=12"), [0., 0., 90., 49.5]);
        assert_eq!(placed("i=1,r=2"), [0., 0., 60., 33.]);
        assert_eq!(placed("i=1,r=3"), [0., 0., 90., 49.5]);
    }

    #[test]
    fn a_crop_shows_its_part_of_the_picture() {
        let placement = {
            let mut terminal = Terminal::new(options()).unwrap();
            terminal.set_cell_size(metrics().image_cell()).unwrap();
            let pixels = "AAAA".repeat(40 * 20);
            let image =
                format!("\x1b_Ga=T,f=24,s=40,v=20,x=10,y=5,w=20,h=10,c=5,r=2;{pixels}\x1b\\");
            terminal.write(image.as_bytes());
            terminal.frame().unwrap().images().remove(0)
        };
        let area = Bounds::new(point(px(100.), px(100.)), size(px(40.), px(30.)));
        let whole = uncropped(area, &placement, size(40., 20.));
        assert_eq!(whole.origin, point(px(80.), px(85.)));
        assert_eq!(whole.size, size(px(80.), px(60.)));
    }
    /// Where the tiles of a run go and all of its image, as left, top, right and
    /// bottom. The image has 20 by 40 pixels, and tiles as large as cells are.
    fn tiled(columns: std::ops::Range<u16>, line: usize, first: (u32, u32)) -> [[f32; 4]; 2] {
        let metrics = metrics();
        let grid = Grid {
            origin: point(px(10.), px(20.)),
            metrics: &metrics,
        };
        let run = TileRun {
            columns,
            first: Tile {
                picture: 1,
                column: first.0,
                row: first.1,
            },
        };
        let (area, whole) = grid.tiles(&run, line, (7.5, 16.5), size(20., 40.));
        [area, whole].map(|bounds| {
            let (start, end) = (
                bounds.origin - grid.origin,
                bounds.bottom_right() - grid.origin,
            );
            [start.x, start.y, end.x, end.y].map(f32::from)
        })
    }

    #[test]
    fn tiles_show_an_image_in_its_own_size_from_a_whole_pixel_on() {
        assert_eq!(
            tiled(0..3, 0, (0, 0)),
            [[0., 0., 20., 16.5], [0., 0., 20., 40.]]
        );
        assert_eq!(
            tiled(0..3, 2, (0, 2)),
            [[0., 33., 20., 40.], [0., 0., 20., 40.]]
        );
        // The first column starts at 7.5, and the first line at 16.5.
        let whole = [7., 16., 27., 56.];
        assert_eq!(tiled(1..4, 1, (0, 0)), [[7., 16., 27., 33.], whole]);
        assert_eq!(tiled(2..3, 2, (1, 1)), [[15., 33., 22.5, 49.5], whole]);
    }

    #[test]
    fn tiles_follow_the_size_of_the_cells() {
        let metrics = metrics();
        let grid = Grid {
            origin: point(px(0.), px(0.)),
            metrics: &metrics,
        };
        let run = TileRun {
            columns: 0..2,
            first: Tile {
                picture: 1,
                column: 0,
                row: 0,
            },
        };
        let (area, whole) = grid.tiles(&run, 0, (15., 33.), size(30., 66.));
        assert_eq!(whole.size, size(px(15.), px(33.)));
        assert_eq!(area.size, size(px(15.), px(16.5)));
    }
}
