//! [`shared_edges`], which finds the safety contour between depth areas.

use geo_types::Geometry;
use njord_geo::geometry::shared_edges;
use wkt::{ToWkt, TryFromWkt};

fn shared(a: &[&str], b: &[&str]) -> Option<String> {
    let parse = |wkt: &[&str]| -> Vec<Geometry> {
        wkt.iter()
            .map(|w| Geometry::try_from_wkt_str(w).unwrap())
            .collect()
    };
    let (a, b) = (parse(a), parse(b));
    shared_edges(&a.iter().collect::<Vec<_>>(), &b.iter().collect::<Vec<_>>())
        .map(|g| g.wkt_string())
}

const LEFT: &str = "POLYGON((0 0,2 0,2 1,2 2,0 2,0 0))";

#[test]
fn a_common_border_is_one_line_whichever_way_the_rings_run() {
    let expected = Some("LINESTRING(2 0,2 1,2 2)".to_owned());
    assert_eq!(
        shared(&[LEFT], &["POLYGON((2 0,4 0,4 2,2 2,2 1,2 0))"]),
        expected
    );
    assert_eq!(
        shared(&[LEFT], &["POLYGON((2 0,2 1,2 2,4 2,4 0,2 0))"]),
        expected
    );
    // The ring of `a` starts in the middle of the border.
    let from_the_middle = "POLYGON((2 1,2 2,0 2,0 0,2 0,2 1))";
    assert_eq!(
        shared(&[from_the_middle], &["POLYGON((2 0,4 0,4 2,2 2,2 1,2 0))"]),
        expected
    );
}

#[test]
fn a_hole_filled_by_a_neighbor_is_a_closed_line() {
    let around = "POLYGON((0 0,9 0,9 9,0 9,0 0),(3 3,3 6,6 6,6 3,3 3))";
    let island = "MULTIPOLYGON(((3 3,6 3,6 6,3 6,3 3)),((20 20,21 20,21 21,20 20)))";
    assert_eq!(
        shared(&[around], &[island]).as_deref(),
        Some("LINESTRING(3 3,3 6,6 6,6 3,3 3)")
    );
}

#[test]
fn separate_borders_are_separate_lines() {
    let neighbors = [
        "POLYGON((2 0,4 0,4 1,2 1,2 0))",
        "POLYGON((0 0,0 2,-1 2,-1 0,0 0))",
    ];
    assert_eq!(
        shared(&[LEFT], &neighbors).as_deref(),
        Some("MULTILINESTRING((2 0,2 1),(0 2,0 0))")
    );
}

#[test]
fn a_cut_edge_may_differ_in_its_last_bits() {
    let neighbor = "POLYGON((2 0,4 0,4 2,2.0000000000001 2,2 1,2 0))";
    assert_eq!(
        shared(&[LEFT], &[neighbor]).as_deref(),
        Some("LINESTRING(2 0,2 1,2 2)")
    );
}

#[test]
fn areas_that_only_touch_share_nothing() {
    assert_eq!(shared(&[LEFT], &["POLYGON((2 2,3 2,3 3,2 2))"]), None);
    assert_eq!(shared(&[LEFT], &["LINESTRING(2 0,2 1)"]), None);
    assert_eq!(shared(&[LEFT], &[]), None);
}
