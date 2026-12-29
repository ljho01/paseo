use std::cell::OnceCell;

use crate::layout_box::{BoxContent, LayoutBox, LineBox};
use crate::units::length;
use crate::Page;

/// A part of a vertical list, from bottom to top.
pub enum VListItem {
    Elem(VListElem),
    Kern(f64),
}

pub struct VListElem {
    pub elem: LayoutBox,
    /// Down from the baseline of the list, for `VListPosition::IndividualShift`.
    pub shift: f64,
    pub margin: [f64; 2],
    /// `svg-align`: at the left whatever is around it.
    pub is_left: bool,
}

impl VListElem {
    pub fn new(elem: LayoutBox) -> Self {
        Self {
            elem,
            shift: 0.0,
            margin: [0.0; 2],
            is_left: false,
        }
    }

    pub fn shifted(elem: LayoutBox, shift: f64) -> Self {
        Self {
            shift,
            ..Self::new(elem)
        }
    }

    pub fn left(elem: LayoutBox) -> Self {
        Self {
            is_left: true,
            ..Self::new(elem)
        }
    }

    fn size(&self) -> f64 {
        self.elem.height + self.elem.depth
    }
}

impl From<VListElem> for VListItem {
    fn from(elem: VListElem) -> Self {
        Self::Elem(elem)
    }
}

impl From<LayoutBox> for VListItem {
    fn from(elem: LayoutBox) -> Self {
        Self::Elem(VListElem::new(elem))
    }
}

/// Where a vertical list is, as the parameters of KaTeX's `makeVList`.
pub enum VListPosition {
    /// The top is that far above the baseline.
    Top(f64),
    /// The bottom is that far below the baseline.
    Bottom(f64),
    /// The baseline of the first child is that far below the baseline.
    Shift(f64),
    /// The baseline is that of the first child.
    FirstBaseline,
}

#[derive(Debug, Clone)]
pub struct VList {
    pub children: Vec<Placed>,
    /// The height of the strut that every child stands on. It is higher than all of them.
    pub strut: f64,
    width: OnceCell<f64>,
    /// The room it takes in a line, which it keeps when KaTeX changes the height of the box.
    pub above: f64,
    pub below: f64,
    /// KaTeX's style sheet makes an inline block of a list right inside another one. That stands
    /// on its lower edge.
    is_block: bool,
}

#[derive(Debug, Clone)]
pub struct Placed {
    pub elem: LayoutBox,
    pub margin: [f64; 2],
    pub is_left: bool,
    /// The top of its strut, up from the baseline of the list.
    pub top: f64,
    width: OnceCell<f64>,
}

impl VList {
    /// The width of its widest child in physical pixels, for its font size.
    pub fn width(&self, font: f64, page: &Page) -> f64 {
        *self.width.get_or_init(|| {
            let widths = self.children.iter().map(|child| {
                let [left, right] = child.margin.map(|margin| length(margin, font));
                left + child.width(font, page) + right
            });
            widths.fold(0.0, f64::max)
        })
    }

    /// The line it makes in the font size `font`.
    pub fn line(&self, font: f64) -> LineBox {
        let [above, below] = [self.above, self.below].map(|size| length(size, font));
        if self.is_block {
            LineBox {
                above: above + below,
                below: 0.0,
            }
        } else {
            LineBox { above, below }
        }
    }
}

impl Placed {
    /// Its width in physical pixels without its margins.
    pub fn width(&self, font: f64, page: &Page) -> f64 {
        *self.width.get_or_init(|| self.elem.block_width(font, page))
    }
}

/// A vertical list whose children each say where they are.
pub fn make_shifted_vlist(elems: Vec<VListElem>) -> LayoutBox {
    // KaTeX puts kerns between them, and the last digits depend on the order of the sums.
    let bottom = elems
        .first()
        .map_or(0.0, |first| -first.shift - first.elem.depth);
    let mut position = bottom;
    let mut size = None;
    let mut items = Vec::with_capacity(2 * elems.len());
    for elem in elems {
        if let Some(size) = size {
            let step = -elem.shift - position - elem.elem.depth;
            items.push(VListItem::Kern(step - size));
            position += step;
        }
        size = Some(elem.size());
        items.push(elem.into());
    }
    make_vlist(VListPosition::Bottom(-bottom), items)
}

pub fn make_vlist(position: VListPosition, items: Vec<VListItem>) -> LayoutBox {
    let size = |item: &VListItem| match item {
        VListItem::Elem(elem) => elem.size(),
        VListItem::Kern(size) => *size,
    };
    let first_depth = match items.first() {
        Some(VListItem::Elem(elem)) => elem.elem.depth,
        _ => 0.0,
    };
    let bottom = match position {
        VListPosition::Top(top) => items.iter().fold(top, |bottom, item| bottom - size(item)),
        VListPosition::Bottom(bottom) => -bottom,
        VListPosition::Shift(shift) => -first_depth - shift,
        VListPosition::FirstBaseline => -first_depth,
    };

    let (mut max_font_size, mut strut) = (0.0_f64, 0.0_f64);
    for item in &items {
        if let VListItem::Elem(VListElem { elem, .. }) = item {
            max_font_size = max_font_size.max(elem.max_font_size);
            strut = strut.max(elem.max_font_size).max(elem.height);
        }
    }
    strut += 2.0;

    let (mut min, mut max, mut current) = (bottom, bottom, bottom);
    let mut children = Vec::with_capacity(items.len());
    for item in items {
        let end = current + size(&item);
        if let VListItem::Elem(mut child) = item {
            make_block(&mut child.elem);
            children.push(Placed {
                top: strut + current + child.elem.depth,
                width: OnceCell::new(),
                margin: child.margin,
                is_left: child.is_left,
                elem: child.elem,
            });
        }
        current = end;
        min = min.min(current);
        max = max.max(current);
    }
    LayoutBox {
        height: max,
        depth: -min,
        max_font_size,
        content: BoxContent::VList(Box::new(VList {
            children,
            strut,
            width: OnceCell::new(),
            above: max.max(0.0),
            below: (-min).max(0.0),
            is_block: false,
        })),
        ..LayoutBox::default()
    }
}

fn make_block(elem: &mut LayoutBox) {
    match &mut elem.content {
        BoxContent::VList(list) => list.is_block = true,
        BoxContent::Fragment(children) => children.iter_mut().for_each(make_block),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(width: f64, height: f64, depth: f64) -> LayoutBox {
        LayoutBox {
            height,
            depth,
            content: BoxContent::Space(width),
            ..LayoutBox::default()
        }
    }

    fn placed(list: &LayoutBox) -> Vec<f64> {
        match &list.content {
            BoxContent::VList(list) => {
                let tops = list.children.iter().map(|child| child.top - list.strut);
                tops.collect()
            }
            _ => panic!("not a list"),
        }
    }

    #[test]
    fn test_vlist_dimensions() {
        let list = make_vlist(
            VListPosition::FirstBaseline,
            vec![
                block(3.0, 2.0, 1.0).into(),
                VListItem::Kern(0.5),
                block(5.0, 1.0, 0.0).into(),
            ],
        );
        assert_eq!((list.height, list.depth), (3.5, 1.0));
        assert_eq!(list.advance(16.0, &Page::default()), 80.0);
        assert_eq!(placed(&list), [0.0, 2.5]);
    }

    #[test]
    fn test_shifted_vlist() {
        let list = make_shifted_vlist(vec![
            VListElem::shifted(block(1.0, 1.0, 0.5), 2.0),
            VListElem::shifted(block(2.0, 1.0, 0.0), -1.0),
        ]);
        assert_eq!((list.height, list.depth), (2.0, 2.5));
        assert_eq!(placed(&list), [-2.0, 1.0]);
    }
}
