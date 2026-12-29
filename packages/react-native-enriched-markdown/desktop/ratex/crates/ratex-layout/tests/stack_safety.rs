use ratex_layout::{display_list, Page};
use ratex_parser::stack_safety::MAX_DEPTH;

/// What the app gives the threads it lays out on. The frames of a debug build are larger.
const STACK_SIZE: usize = if cfg!(debug_assertions) { 32 } else { 8 } << 20;

/// Lays a formula out in half of the stack, and says whether it was not refused.
fn lays_out(input: String) -> bool {
    std::thread::Builder::new()
        .stack_size(STACK_SIZE / 2)
        .spawn(move || display_list(&input, true, &Page::default()).is_ok())
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn the_deepest_formulas_fit_the_stack() {
    let nested = |prefix: &str, suffix: &str, depth: usize| {
        format!("{}x{}", prefix.repeat(depth), suffix.repeat(depth))
    };
    for (prefix, suffix) in [
        ("{", "}"),
        ("x^{", "}"),
        (r"\frac{1}{", "}"),
        (r"\sqrt{", "}"),
        (r"\hat{", "}"),
        (r"\underbrace{", "}"),
        (r"\textcolor{red}{", "}"),
        (r"\left(", r"\right)"),
        (r"\begin{matrix}", r"\end{matrix}"),
        (r"\text{$", "$}"),
        (r"\fbox{$", "$}"),
    ] {
        let deepest = (0..MAX_DEPTH)
            .take_while(|&depth| lays_out(nested(prefix, suffix, depth)))
            .last();
        assert!(deepest > Some(20), "{prefix} is refused after {deepest:?}");
        assert!(!lays_out(nested(prefix, suffix, 5000)), "{prefix}");
    }
}
