use crate::layout_box::MathClass;

/// Spacing between two atoms in mu (1 mu = 1/18 em), as in KaTeX's `spacingData.ts`.
///
/// `tight` is for script and scriptscript styles, where only thin spaces around operators stay.
pub fn atom_spacing(left: MathClass, right: MathClass, tight: bool) -> Option<f64> {
    use MathClass::*;
    const THIN: Option<f64> = Some(3.0);
    const MEDIUM: Option<f64> = Some(4.0);
    const THICK: Option<f64> = Some(5.0);

    if tight {
        return match (left, right) {
            (Ord | Op | Close | Inner, Op) | (Op, Ord) => THIN,
            _ => None,
        };
    }
    match (left, right) {
        (Ord, Op | Inner) => THIN,
        (Ord, Bin) => MEDIUM,
        (Ord, Rel) => THICK,

        (Op, Ord | Op | Inner) => THIN,
        (Op, Rel) => THICK,

        (Bin, Ord | Op | Open | Inner) => MEDIUM,
        (Rel, Ord | Op | Open | Inner) => THICK,

        (Close, Op | Inner) => THIN,
        (Close, Bin) => MEDIUM,
        (Close, Rel) => THICK,

        (Punct, Ord | Op | Open | Close | Punct | Inner) => THIN,
        (Punct, Rel) => THICK,

        (Inner, Ord | Op | Open | Punct | Inner) => THIN,
        (Inner, Bin) => MEDIUM,
        (Inner, Rel) => THICK,

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ord_bin_spacing() {
        let space = atom_spacing(MathClass::Ord, MathClass::Bin, false);
        assert_eq!(space, Some(4.0));
    }

    #[test]
    fn test_ord_rel_spacing() {
        let space = atom_spacing(MathClass::Ord, MathClass::Rel, false);
        assert_eq!(space, Some(5.0));
    }

    #[test]
    fn test_tight_ord_bin() {
        assert_eq!(atom_spacing(MathClass::Ord, MathClass::Bin, true), None);
    }

    #[test]
    fn test_tight_ord_op() {
        let space = atom_spacing(MathClass::Ord, MathClass::Op, true);
        assert_eq!(space, Some(3.0));
    }

    #[test]
    fn test_open_ord_no_space() {
        assert_eq!(atom_spacing(MathClass::Open, MathClass::Ord, false), None);
    }
}
