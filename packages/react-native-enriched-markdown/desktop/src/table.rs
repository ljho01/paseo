//! How wide a browser makes the columns of a table.

/// The least and the most a column can use, cell padding included.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColumnRange {
    pub least: f32,
    pub most: f32,
}

impl ColumnRange {
    pub fn cover(&mut self, least: f32, most: f32) {
        self.least = self.least.max(least);
        self.most = self.most.max(most).max(self.least);
    }
}

/// Shares `avail` between the columns. Where there is room for all of them each
/// grows with what it holds; otherwise each gives up part of what it could do
/// without, and none is narrower than its longest word. A table that `fills` its
/// width takes the room that is left.
pub fn column_widths(columns: &[ColumnRange], avail: Option<f32>, fills: bool) -> Vec<f32> {
    let least: f32 = columns.iter().map(|column| column.least).sum();
    let most: f32 = columns.iter().map(|column| column.most).sum();
    let avail = avail.unwrap_or(most);
    if avail >= most {
        let grow = if fills && most > 0.0 {
            avail / most
        } else {
            1.0
        };
        return columns.iter().map(|column| column.most * grow).collect();
    }
    let share = if most > least {
        ((avail - least) / (most - least)).max(0.0)
    } else {
        0.0
    };
    columns
        .iter()
        .map(|column| column.least + (column.most - column.least) * share)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(ranges: &[(f32, f32)]) -> Vec<ColumnRange> {
        ranges
            .iter()
            .map(|&(least, most)| ColumnRange { least, most })
            .collect()
    }

    #[test]
    fn spare_room_goes_to_the_columns_that_hold_more() {
        let widths = column_widths(&columns(&[(50.0, 100.0), (50.0, 300.0)]), Some(800.0), true);
        assert_eq!(widths, [200.0, 600.0]);
        let fitted = column_widths(
            &columns(&[(50.0, 100.0), (50.0, 300.0)]),
            Some(800.0),
            false,
        );
        assert_eq!(fitted, [100.0, 300.0]);
    }

    #[test]
    fn a_narrow_table_shrinks_what_can_wrap() {
        let widths = column_widths(&columns(&[(80.0, 80.0), (100.0, 500.0)]), Some(380.0), true);
        assert_eq!(widths, [80.0, 300.0]);
    }

    #[test]
    fn a_table_is_never_narrower_than_its_words() {
        let widths = column_widths(
            &columns(&[(200.0, 400.0), (300.0, 900.0)]),
            Some(100.0),
            true,
        );
        assert_eq!(widths, [200.0, 300.0]);
    }
}
