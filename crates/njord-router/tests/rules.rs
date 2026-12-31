//! Each rule of the route search, on a small synthetic chart (`docs/AUTO_ROUTE.md`, "The rules").

mod common;

use std::time::Duration;

use common::*;
use njord_model::RouteErrorCode;
use njord_router::cell::{MAX_LEVEL, TILE_CELLS, TileId, code_depth, to_cells};
use njord_router::cost::Stop;
use njord_router::pack::write_generation;
use njord_router::search::{Failure, routes};
use serde_json::json;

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
    assert_eq!(routes[0].shallowest_meters, 30.0);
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
                json!({"DRVAL1": 4.0}),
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
        bar.best(&asked).0.shallowest_meters < 5.0,
        "1 m of draft crosses the bar"
    );
    asked.draft = Some(4.0);
    let (route, _) = bar.best(&asked);
    assert_eq!(route.shallowest_meters, 30.0, "4 m of draft goes round it");
    // Without a draft the least depth is 5 m.
    asked.draft = None;
    assert_eq!(bar.best(&asked).0.shallowest_meters, 30.0);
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
fn a_separation_zone_is_never_crossed() {
    let sea = sea(vec![(
        "TSEZNE",
        area(-3000.0, -300.0, 2000.0, 300.0),
        json!({}),
    )]);
    let (_, places) = sea.best(&request((0.0, -2000.0), (0.0, 2000.0)));
    assert_eq!(inside(&places, -3000.0, -300.0, 2000.0, 300.0), 0.0);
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
fn a_traffic_lane_is_crossed_nearly_square() {
    let sea = sea(vec![(
        "TSSLPT",
        area(-HALF, -500.0, HALF, 500.0),
        json!({"ORIENT": 90}),
    )]);
    let (route, places) = sea.best(&request((-3000.0, -2500.0), (3000.0, 2500.0)));
    // Straight across the corner would be 1560 m in the lane; square is 1000 m.
    assert!(inside(&places, -HALF, -500.0, HALF, 500.0) < 1100.0);
    assert!(route.lane_meters < 1100.0);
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
    asked.height = Some(60.0);
    assert_eq!(refusal(sea.routes(&asked)), RouteErrorCode::NoRoute);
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
                json!({"DRVAL1": 0.0}),
            ),
            object(
                "sea",
                "DEPARE",
                area(-HALF, -HALF, HALF, -60.0),
                json!({"DRVAL1": 0.0}),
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
            object("harbor", "DEPARE", harbor, json!({"DRVAL1": 1.0})),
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
    assert_eq!(route.shallowest_meters, 30.0);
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
    assert!(near.shallowest_meters > 0.0);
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
    let sea = sea(vec![(
        "LNDARE",
        area(-200.0, -HALF, 200.0, HALF),
        json!({}),
    )]);
    assert_eq!(
        refusal(sea.routes(&request(WEST, EAST))),
        RouteErrorCode::NoRoute
    );
    assert_eq!(
        refusal(sea.routes(&request(EAST, (20_000.0, 0.0)))),
        RouteErrorCode::Uncharted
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
