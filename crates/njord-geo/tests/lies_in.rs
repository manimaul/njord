//! [`lies_in`], which decides whether a hazard lies in a depth area.

use geo_types::Geometry;
use njord_geo::geometry::lies_in;
use wkt::TryFromWkt;

fn geometry(wkt: &str) -> Geometry {
    Geometry::try_from_wkt_str(wkt).unwrap()
}

#[test]
fn an_edge_holds_points_and_lines_but_not_areas() {
    let area = "POLYGON((0 0,4 0,4 4,0 4,0 0),(1 1,2 1,2 2,1 2,1 1))";
    for (wkt, expected) in [
        ("POINT(3 3)", true),
        ("POINT(4 2)", true),
        ("POINT(5 2)", false),
        ("POINT(1.5 1.5)", false), // in the hole
        ("LINESTRING(3 3,6 3)", true),
        ("LINESTRING(5 3,6 3)", false),
        ("POLYGON((3 0,5 0,5 4,3 4,3 0))", true),
        ("POLYGON((3 3,3.5 3,3.5 3.5,3 3))", true),
        ("POLYGON((4 0,5 0,5 4,4 4,4 0))", false), // shares an edge
        ("POLYGON((3.999999 0,5 0,5 4,4 4,3.999999 0))", false), // a sliver
        ("POLYGON((1 1,2 1,2 2,1 2,1 1))", false), // fills the hole
        (
            "MULTIPOLYGON(((5 0,6 0,6 1,5 0)),((0 0,1 0,1 1,0 0)))",
            true,
        ),
    ] {
        assert_eq!(lies_in(&geometry(wkt), &geometry(area)), expected, "{wkt}");
    }
    assert!(!lies_in(
        &geometry("POINT(1 0)"),
        &geometry("LINESTRING(0 0,2 0)")
    ));
}
