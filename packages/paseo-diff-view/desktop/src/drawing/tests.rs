use serde_json::json;

use super::*;

fn fragment(json: serde_json::Value) -> Vec<(f32, String, Vec<(usize, u32)>)> {
    let fragment: Fragment = serde_json::from_value(json).unwrap();
    fragment
        .pieces
        .into_iter()
        .map(|piece| (piece.x, piece.text.to_string(), piece.colors))
        .collect()
}

fn file(top: f32, bottom: f32) -> serde_json::Value {
    json!({
        "path": format!("{top}.ts"), "name": "a.ts", "directory": "", "additions": "+1",
        "deletions": "-1", "change": "modified", "top": top, "bottom": bottom,
        "headerHeight": 30, "collapsed": false, "gutterWidth": 30, "contentWidth": 500,
        "offset": 0,
    })
}

fn drawing(files: &[serde_json::Value], rows: &[serde_json::Value]) -> Drawing {
    let typeface = json!({ "family": "", "size": 13, "statSize": 12 });
    let colors = json!({
        "surface": 0, "headerSurface": 0, "headerActiveSurface": 0, "headerBorder": 0,
        "border": 0, "foreground": 0, "foregroundMuted": 0, "added": 0, "deleted": 0,
        "modified": 0, "selection": 0,
    });
    serde_json::from_value(json!({
        "width": 400, "lineHeight": 20, "code": typeface, "header": typeface, "colors": colors,
        "files": files, "rows": rows,
    }))
    .unwrap()
}

#[test]
fn colors_become_runs_of_bytes() {
    assert_eq!(
        fragment(json!({ "text": "한 = 🚀;", "colors": [2, 1, 2, 2, 3, 3] })),
        [(0., "한 = 🚀;".to_string(), vec![(4, 1), (2, 2), (5, 3)])]
    );
}

#[test]
fn text_is_cut_at_its_seams() {
    let pieces = fragment(json!({
        "text": "abcdef", "colors": [1, 1, 4, 2, 1, 3], "seams": [2, 14.5, 4, 29],
    }));

    assert_eq!(
        pieces,
        [
            (0., "ab".to_string(), vec![(1, 1), (1, 2)]),
            (14.5, "cd".to_string(), vec![(2, 2)]),
            (29., "ef".to_string(), vec![(1, 2), (1, 3)]),
        ]
    );
}

#[test]
fn only_the_pieces_in_view_are_painted() {
    let fragment: Fragment = serde_json::from_value(json!({
        "text": "abcdef", "colors": [6, 1], "seams": [2, 10, 4, 20],
    }))
    .unwrap();
    let shown = |left, right| {
        fragment
            .pieces_between(left, right)
            .iter()
            .map(|piece| piece.text.as_ref())
            .collect::<String>()
    };

    assert_eq!(shown(0., 5.), "ab");
    assert_eq!(shown(9., 11.), "abcd");
    assert_eq!(shown(15., 100.), "cdef");
    assert_eq!(shown(500., 600.), "ef");
}

#[test]
fn a_header_is_pinned_until_the_next_file_pushes_it_out() {
    let drawing = drawing(&[file(0., 200.), file(200., 230.), file(230., 400.)], &[]);

    assert_eq!(drawing.pinned_header(0.), None);
    assert_eq!(drawing.pinned_header(50.), Some((0, 50.)));
    assert_eq!(drawing.pinned_header(190.), Some((0, 170.)));
    // A collapsed file is all header, so there is nothing to pin it over.
    assert_eq!(drawing.pinned_header(210.), None);
    assert_eq!(drawing.pinned_header(400.), None);
}

#[test]
fn rows_and_files_are_found_by_height() {
    let row =
        |top: f32| json!({ "file": 0, "top": top, "height": 20, "reviewHeight": 0, "cells": [] });
    let drawing = drawing(
        &[file(0., 100.), file(100., 200.)],
        &[row(30.), row(50.), row(70.)],
    );

    assert_eq!(drawing.files_between(99., 101.), 0..2);
    assert_eq!(drawing.files_between(100., 101.), 1..2);
    assert_eq!(drawing.files_between(300., 400.), 2..2);
    let tops: Vec<f32> = drawing
        .rows_between(50., 71.)
        .iter()
        .map(|row| row.top)
        .collect();
    assert_eq!(tops, [50., 70.]);
    assert_eq!(drawing.file_at(200.), None);
}
