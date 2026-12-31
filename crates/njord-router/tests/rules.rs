//! Each rule of the route search, on a small synthetic chart (`docs/AUTO_ROUTE.md`, "The rules").

mod common;

use std::time::Duration;

use common::*;
use geo_types::Geometry;
use njord_model::RouteErrorCode;
use njord_router::cell::{MAX_LEVEL, TILE_CELLS, TileId, code_depth, to_cells};
use njord_router::cost::Stop;
use njord_router::pack::write_generation;
use njord_router::raster::ChartObject;
use njord_router::search::{Failure, routes};
use serde_json::{Value, json};

const WEST: (f64, f64) = (-4000.0, 0.0);
const EAST: (f64, f64) = (4000.0, 0.0);

fn refusal(result: Result<Vec<njord_model::RouteCandidate>, Failure>) -> RouteErrorCode {
    result.expect_err("a refusal").code()
}

#[test]
fn open_water_is_one_straight_leg() {
    let sea = sea(vec![]);
    let routes = sea.routes(&request(WEST, EAST)).unwrap();
    assert_eq!(routes.len(), 1, "there is no second way through open water");
    assert_eq!(routes[0].points.len(), 2);
    assert!((routes[0].distance_meters - 8000.0).abs() < 20.0);
    assert_eq!(routes[0].shallowest_meters, Some(30.0));
    assert_eq!(routes[0].relative_cost, 1.0);
    let asked = request(WEST, EAST);
    assert_eq!(routes[0].points, [asked.start, asked.end]);
}

#[test]
fn an_island_is_passed_on_either_side() {
    let sea = sea(vec![(
        "LNDARE",
        area(-800.0, -1200.0, 800.0, 1000.0),
        json!({}),
    )]);
    let routes = sea.routes(&request(WEST, EAST)).unwrap();
    assert_eq!(routes.len(), 2);
    let sides: Vec<bool> = routes
        .iter()
        .map(|route| {
            let places = places(route);
            assert_eq!(inside(&places, -800.0, -1200.0, 800.0, 1000.0), 0.0);
            assert!(
                places
                    .iter()
                    .all(|p| p.0.abs() > 780.0 || p.1 > 1020.0 || p.1 < -1220.0)
            );
            places.iter().any(|p| p.1 > 1000.0)
        })
        .collect();
    assert_eq!(sides, [true, false], "the shorter way is the first");
    assert!(routes[1].relative_cost >= 1.0 && routes[1].relative_cost <= 1.3);
}

#[test]
fn a_way_that_costs_much_more_is_not_offered() {
    // Round the north it is short, round the south more than twice as long.
    let sea = sea(vec![(
        "LNDARE",
        area(-300.0, -4500.0, 300.0, 300.0),
        json!({}),
    )]);
    let routes = sea.routes(&request((-1500.0, 0.0), (1500.0, 0.0))).unwrap();
    assert_eq!(routes.len(), 1);
}

#[test]
fn the_draft_decides_what_is_too_shallow() {
    // A bar across the whole chart, 4 m deep, with a gap in the north.
    let sea = sea(vec![
        ("LNDARE", area(-200.0, 4400.0, 200.0, HALF), json!({})),
        ("LNDARE", area(-200.0, -HALF, 200.0, -100.0), json!({})),
        ("LNDARE", area(-200.0, 100.0, 200.0, 3600.0), json!({})),
    ]);
    // The sea is 30 m deep everywhere, so both go through the near gap.
    let mut asked = request(WEST, EAST);
    assert!(inside(&sea.best(&asked).1, -200.0, -100.0, 200.0, 100.0) > 300.0);

    let whole = area(-HALF, -HALF, HALF, HALF);
    let bar = draw(
        &[chart("sea", 12_000, whole)],
        &[
            object(
                "sea",
                "DEPARE",
                area(-HALF, -HALF, -200.0, HALF),
                json!({"DRVAL1": 30.0}),
            ),
            object(
                "sea",
                "DEPARE",
                area(200.0, -HALF, HALF, HALF),
                json!({"DRVAL1": 30.0}),
            ),
            object(
                "sea",
                "DEPARE",
                area(-200.0, -HALF, 200.0, 3600.0),
                json!({"DRVAL1": 4.0, "DRVAL2": 4.5}),
            ),
            object(
                "sea",
                "DEPARE",
                area(-200.0, 3600.0, 200.0, HALF),
                json!({"DRVAL1": 30.0}),
            ),
        ],
    );
    asked.draft = Some(1.0);
    assert!(
        bar.best(&asked).0.shallowest_meters < Some(5.0),
        "1 m of draft crosses the bar"
    );
    asked.draft = Some(4.0);
    let (route, _) = bar.best(&asked);
    assert_eq!(
        route.shallowest_meters,
        Some(30.0),
        "4 m of draft goes round it"
    );
    // Without a draft the least depth is 5 m.
    asked.draft = None;
    assert_eq!(bar.best(&asked).0.shallowest_meters, Some(30.0));
}

#[test]
fn hazards_are_kept_clear_of() {
    let sea = sea(vec![
        ("UWTROC", point(-2000.0, 0.0), json!({"WATLEV": 4})),
        ("WRECKS", point(0.0, 0.0), json!({"CATWRK": 2})),
        ("BOYLAT", point(1000.0, 0.0), json!({})),
        // Deeper than this vessel needs, so it is no hazard to it.
        ("OBSTRN", point(2000.0, 0.0), json!({"VALSOU": 12.0})),
    ]);
    let (_, places) = sea.best(&request(WEST, EAST));
    assert!(closest(&places, at_meters(-2000.0)) >= 40.0);
    assert!(closest(&places, at_meters(0.0)) >= 40.0);
    assert!(closest(&places, at_meters(1000.0)) >= 15.0);
    assert!(closest(&places, at_meters(2000.0)) < 40.0);
    let mut deep = request(WEST, EAST);
    deep.draft = Some(12.0);
    let (_, places) = sea.best(&deep);
    assert!(closest(&places, at_meters(2000.0)) >= 40.0);
}

fn at_meters(x: f64) -> (f64, f64) {
    (x, 0.0)
}

#[test]
fn a_separation_zone_is_crossed_with_its_lanes() {
    let sea = sea(vec![
        (
            "TSSLPT",
            area(-HALF, 200.0, HALF, 700.0),
            json!({"ORIENT": 270}),
        ),
        ("TSEZNE", area(-HALF, -200.0, HALF, 200.0), json!({})),
        (
            "TSSLPT",
            area(-HALF, -700.0, HALF, -200.0),
            json!({"ORIENT": 90}),
        ),
    ]);
    let (route, places) = sea.best(&request((0.0, -2000.0), (0.0, 2000.0)));
    assert!(route.distance_meters < 4010.0, "straight across");
    assert!(inside(&places, -HALF, -200.0, HALF, 200.0) > 390.0);
    assert!((route.lane_meters - 1400.0).abs() < 30.0);
}

#[test]
fn an_area_that_may_not_be_entered_is_gone_round() {
    let zone = area(-500.0, -500.0, 500.0, 500.0);
    let closed = sea(vec![("RESARE", zone.clone(), json!({"RESTRN": ["7"]}))]);
    let (_, places) = closed.best(&request(WEST, EAST));
    assert_eq!(inside(&places, -500.0, -500.0, 500.0, 500.0), 0.0);
    // No anchoring is no reason to go round.
    let anchoring = sea(vec![("RESARE", zone, json!({"RESTRN": ["1"]}))]);
    assert_eq!(anchoring.best(&request(WEST, EAST)).0.points.len(), 2);
}

#[test]
fn a_traffic_lane_is_crossed_where_that_is_shorter() {
    // Round the end of the lane it is more than twice as far.
    let sea = sea(vec![(
        "TSSLPT",
        area(-3000.0, -500.0, 3000.0, 500.0),
        json!({"ORIENT": 90}),
    )]);
    let (route, _) = sea.best(&request((-500.0, -1000.0), (500.0, 1000.0)));
    assert!(route.distance_meters < 2300.0, "{}", route.distance_meters);
    assert!(route.lane_meters > 990.0);
}

#[test]
fn a_route_along_a_traffic_lane_stays_outside_of_it() {
    let sea = sea(vec![(
        "TSSLPT",
        area(-HALF, -500.0, HALF, 500.0),
        json!({"ORIENT": 90}),
    )]);
    let (route, places) = sea.best(&request((-4000.0, 520.0), (4000.0, 520.0)));
    assert!(route.lane_meters < 50.0, "{}", route.lane_meters);
    assert!(
        places.iter().all(|p| p.1 < 900.0),
        "and does not go far from it"
    );
}

#[test]
fn a_bridge_is_passed_only_where_the_mast_fits() {
    let sea = sea(vec![
        (
            "BRIDGE",
            area(-20.0, -HALF, 20.0, 1500.0),
            json!({"CATBRG": ["1"], "VERCLR": 12.0}),
        ),
        (
            "BRIDGE",
            area(-20.0, 1500.0, 20.0, 2500.0),
            json!({"CATBRG": ["1"], "VERCLR": 40.0}),
        ),
        (
            "BRIDGE",
            area(-20.0, 2500.0, 20.0, HALF),
            json!({"CATBRG": ["1"]}),
        ),
    ]);
    let mut asked = request(WEST, EAST);
    asked.height = Some(18.0);
    let (route, places) = sea.best(&asked);
    assert!(
        places
            .iter()
            .any(|p| p.0.abs() < 20.0 && (1500.0..2500.0).contains(&p.1))
    );
    assert_eq!(route.lowest_overhead_meters, Some(40.0));
    asked.height = Some(9.0);
    assert_eq!(sea.best(&asked).0.lowest_overhead_meters, Some(12.0));
    // Nothing is known of the part in the north. It is the last resort, and the answer says 0.
    asked.height = Some(60.0);
    let (route, places) = sea.best(&asked);
    assert!(places.iter().any(|p| p.0.abs() < 20.0 && p.1 > 2500.0));
    assert_eq!(route.lowest_overhead_meters, Some(0.0));
    // Of a height nobody gave, the answer says how low the bridge is.
    asked.height = None;
    assert_eq!(sea.best(&asked).0.lowest_overhead_meters, Some(12.0));
}

#[test]
fn a_channel_is_followed_near_its_middle() {
    let whole = area(-HALF, -HALF, HALF, HALF);
    let channel = |west, east| area(west, -60.0, east, 60.0);
    let grid = draw(
        &[chart("sea", 12_000, whole)],
        &[
            object(
                "sea",
                "DEPARE",
                area(-HALF, 60.0, HALF, HALF),
                json!({"DRVAL1": 0.0, "DRVAL2": 1.8}),
            ),
            object(
                "sea",
                "DEPARE",
                area(-HALF, -HALF, HALF, -60.0),
                json!({"DRVAL1": 0.0, "DRVAL2": 1.8}),
            ),
            object(
                "sea",
                "DRGARE",
                channel(-HALF, HALF),
                json!({"DRVAL1": 8.0}),
            ),
        ],
    );
    let (_, places) = grid.best(&request((-4000.0, 50.0), (4000.0, 50.0)));
    let middle = places.iter().filter(|p| p.0.abs() < 3000.0);
    assert!(middle.clone().count() > 0);
    assert!(middle.into_iter().all(|p| p.1.abs() < 25.0));
}

#[test]
fn the_most_detailed_chart_decides() {
    let whole = area(-HALF, -HALF, HALF, HALF);
    let harbor = area(-1000.0, -1000.0, 1000.0, 1000.0);
    let grid = draw(
        &[
            chart("coast", 90_000, whole.clone()),
            chart("harbor", 12_000, harbor.clone()),
        ],
        &[
            object("coast", "DEPARE", whole, json!({"DRVAL1": 30.0})),
            object(
                "harbor",
                "DEPARE",
                harbor,
                json!({"DRVAL1": 1.0, "DRVAL2": 1.8}),
            ),
            // Under the harbor chart, which knows better: nothing is there.
            object(
                "coast",
                "LNDARE",
                area(600.0, -100.0, 800.0, 100.0),
                json!({}),
            ),
        ],
    );
    let (route, places) = grid.best(&request(WEST, EAST));
    assert_eq!(route.shallowest_meters, Some(30.0));
    assert_eq!(inside(&places, -990.0, -990.0, 990.0, 990.0), 0.0);
    // The water of the harbor chart is 1 m deep where the coast chart has land.
    let position = at(700.0, 0.0);
    let (x, y) = to_cells(MAX_LEVEL, position.0, position.1);
    let (x, y) = (x as i32, y as i32);
    let tile = grid
        .grid
        .tile(TileId::new(MAX_LEVEL, x / TILE_CELLS, y / TILE_CELLS))
        .unwrap()
        .unwrap();
    let depth = tile
        .depth
        .get((y % TILE_CELLS * TILE_CELLS + x % TILE_CELLS) as usize);
    assert_eq!(code_depth(depth), 1.0);
}

#[test]
fn an_end_is_moved_to_water_only_when_some_is_near() {
    let sea = sea(vec![
        ("LNDARE", area(-HALF, -HALF, -3000.0, HALF), json!({})),
        // A jetty, at which the trip ends.
        (
            "SLCONS",
            line(&[(4000.0, -100.0), (4000.0, 100.0)]),
            json!({}),
        ),
    ]);
    let near = sea.best(&request((-3100.0, 0.0), EAST)).0;
    assert_eq!(near.points[0], request((-3100.0, 0.0), EAST).start);
    assert_eq!(near.doubtful_meters + near.uncharted_meters, 0.0);
    assert_eq!(
        refusal(sea.routes(&request((-4000.0, 0.0), EAST))),
        RouteErrorCode::StartNotNavigable
    );
    assert_eq!(
        refusal(sea.routes(&request(EAST, (-4000.0, 0.0)))),
        RouteErrorCode::EndNotNavigable
    );
}

#[test]
fn what_cannot_be_searched_is_refused_with_the_reason() {
    let sea = lake(vec![
        object(
            "sea",
            "DEPARE",
            area(-HALF, -HALF, HALF, HALF),
            json!({"DRVAL1": 30.0}),
        ),
        object("sea", "LNDARE", area(-200.0, -HALF, 200.0, HALF), json!({})),
    ]);
    assert_eq!(
        refusal(sea.routes(&request(WEST, EAST))),
        RouteErrorCode::NoRoute
    );
    assert_eq!(
        refusal(sea.routes(&request(EAST, (1_500_000.0, 0.0)))),
        RouteErrorCode::TooFar
    );
    let mut wrong = request(WEST, EAST);
    wrong.draft = Some(-1.0);
    assert_eq!(refusal(sea.routes(&wrong)), RouteErrorCode::InvalidRequest);
    wrong = request(WEST, EAST);
    wrong.end.latitude = f64::NAN;
    assert_eq!(refusal(sea.routes(&wrong)), RouteErrorCode::InvalidRequest);
}

#[test]
fn a_search_ends_with_its_time_and_its_memory() {
    let sea = sea(vec![]);
    let asked = request(WEST, EAST);
    let result = routes(&sea.grid, &asked, &budget(Duration::ZERO, 1 << 30));
    assert_eq!(result, Err(Failure::Stopped(Stop::Timeout)));
    let small = budget(Duration::from_secs(60), 1 << 16);
    assert_eq!(
        routes(&sea.grid, &asked, &small),
        Err(Failure::Stopped(Stop::Memory))
    );
}

#[test]
fn a_new_generation_drops_the_cached_grid() {
    let sea = sea(vec![]);
    sea.routes(&request(WEST, EAST)).unwrap();
    assert!(sea.grid.stats().bytes > 0);
    assert!(!sea.grid.refresh());
    write_generation(&sea.dir, "2").unwrap();
    assert!(sea.grid.refresh());
    assert_eq!(sea.grid.stats().bytes, 0);
}

#[test]
fn a_hazard_closes_only_its_own_place() {
    // A passage 60 m wide with a dolphin at each side, closer than hazards are passed otherwise.
    let gate = |extra: Vec<(&'static str, Geometry, Value)>| {
        let mut objects = vec![
            ("LNDARE", area(-200.0, 30.0, 200.0, HALF), json!({})),
            ("LNDARE", area(-200.0, -HALF, 200.0, -30.0), json!({})),
            ("OBSTRN", point(0.0, 25.0), json!({})),
            ("OBSTRN", point(0.0, -25.0), json!({})),
        ];
        objects.extend(extra);
        sea(objects)
    };
    let (route, places) = gate(vec![]).best(&request(WEST, EAST));
    assert!(inside(&places, -200.0, -30.0, 200.0, 30.0) > 390.0);
    assert!(closest(&places, (0.0, 25.0)) > 10.0);
    assert!(route.doubtful_meters > 40.0, "and the answer says so");
    // A boom right across it closes it.
    let boom = line(&[(0.0, -40.0), (0.0, 40.0)]);
    let (_, places) = gate(vec![("OBSTRN", boom, json!({}))]).best(&request(WEST, EAST));
    assert_eq!(inside(&places, -200.0, -30.0, 200.0, 30.0), 0.0);
}

/// The grid of `objects` on a 1:12000 chart named `sea`, with land all around it on another.
fn lake(mut objects: Vec<ChartObject>) -> TestGrid {
    let around = area(-1.9 * HALF, -1.9 * HALF, 1.9 * HALF, 1.9 * HALF);
    objects.push(object("coast", "LNDARE", around.clone(), json!({})));
    draw(
        &[
            chart("coast", 180_000, around),
            chart("sea", 12_000, area(-HALF, -HALF, HALF, HALF)),
        ],
        &objects,
    )
}

/// A sea with a bar across it whose charted depth is from 1.8 to 5.4 m, on a chart of `scale`, and
/// in the north a gap of deep water from `gap` on.
fn bar(scale: i32, range: [f64; 2], gap: f64) -> TestGrid {
    let whole = area(-HALF, -HALF, HALF, HALF);
    let deep = |west, south, east, north| {
        object(
            "sea",
            "DEPARE",
            area(west, south, east, north),
            json!({"DRVAL1": 30.0, "DRVAL2": 50.0}),
        )
    };
    draw(
        &[chart("sea", scale, whole)],
        &[
            deep(-HALF, -HALF, -200.0, HALF),
            deep(200.0, -HALF, HALF, HALF),
            deep(-200.0, gap, 200.0, HALF),
            object(
                "sea",
                "DEPARE",
                area(-200.0, -HALF, 200.0, gap),
                json!({"DRVAL1": range[0], "DRVAL2": range[1]}),
            ),
        ],
    )
}

#[test]
fn water_that_may_be_deep_enough_is_the_last_resort_and_not_a_refusal() {
    // 2 m of draft needs 2.5 m.
    let asked = request(WEST, EAST);
    let (route, _) = bar(12_000, [1.8, 5.4], HALF).best(&asked);
    assert!((route.doubtful_meters - 400.0).abs() < 30.0);
    assert_eq!(route.shallowest_meters, Some(1.8));
    // With deep water not far away it goes there.
    let (route, _) = bar(12_000, [1.8, 5.4], 1000.0).best(&asked);
    assert_eq!(route.doubtful_meters, 0.0);
    assert_eq!(route.shallowest_meters, Some(30.0));
}

#[test]
fn only_a_large_scale_chart_closes_water_that_is_too_shallow() {
    let asked = request(WEST, EAST);
    let depths = |west, east, range: [f64; 2]| {
        let props = json!({"DRVAL1": range[0], "DRVAL2": range[1]});
        object("sea", "DEPARE", area(west, -HALF, east, HALF), props)
    };
    let large = lake(vec![
        depths(-HALF, -200.0, [30.0, 50.0]),
        depths(-200.0, 200.0, [0.0, 1.8]),
        depths(200.0, HALF, [30.0, 50.0]),
    ]);
    assert_eq!(refusal(large.routes(&asked)), RouteErrorCode::NoRoute);
    let (route, _) = bar(180_000, [0.0, 1.8], HALF).best(&asked);
    assert!(route.doubtful_meters > 400.0);
}

#[test]
fn uncharted_water_is_no_reason_to_refuse() {
    // From the chart into the open, and between two places no chart covers.
    let sea = sea(vec![]);
    let (route, _) = sea.best(&request(EAST, (20_000.0, 0.0)));
    assert!((route.uncharted_meters - 15_000.0).abs() < 300.0);
    assert_eq!(route.shallowest_meters, Some(30.0));
    let (route, _) = sea.best(&request((30_000.0, 0.0), (35_000.0, 0.0)));
    assert!(route.uncharted_meters > 4900.0);
    assert_eq!(route.shallowest_meters, None);
    // An unsurveyed area is gone round where there is charted water beside it.
    let hole = draw(
        &[chart("sea", 12_000, area(-HALF, -HALF, HALF, HALF))],
        &[
            object(
                "sea",
                "DEPARE",
                area(-HALF, -HALF, HALF, HALF),
                json!({"DRVAL1": 30.0}),
            ),
            object(
                "sea",
                "UNSARE",
                area(-500.0, -500.0, 500.0, 500.0),
                json!({}),
            ),
        ],
    );
    let (route, _) = hole.best(&request(WEST, EAST));
    assert_eq!(route.uncharted_meters, 0.0);
}

#[test]
fn a_gap_narrower_than_the_distance_kept_from_land_is_still_a_way() {
    let sea = sea(vec![
        ("LNDARE", area(-200.0, 20.0, 200.0, HALF), json!({})),
        ("LNDARE", area(-200.0, -HALF, 200.0, -20.0), json!({})),
    ]);
    let (_, places) = sea.best(&request(WEST, EAST));
    assert!(inside(&places, -200.0, -20.0, 200.0, 20.0) > 390.0);
}
