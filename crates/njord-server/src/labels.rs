//! The labels of a tile's lines and areas: clearances, names, and the symbols that go once on each
//! (`njord_symbology::layers::label`).
//!
//! The label of an object is in the middle of all of it, or of all its spans and pieces on several charts, and only
//! the tile that holds that place has it. So that every tile finds the same place without asking its neighbors,
//! [`find`] reads the objects in the tile whole, and all that share a label with them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use geo::{BooleanOps, BoundingRect, Contains, Distance, Euclidean, Intersects};
use geo_types::{Coord, Geometry, MultiLineString, MultiPolygon, Point, Rect, coord};
use njord_db::{ChartInfo, Db, WholeFeature, WholeFeatureQuery};
use njord_geo::geometry::{difference, envelope, is_empty};
use njord_geo::{Gap, LabelPlace, TILE_SYSTEM, label_places, places_near, to_world};
use njord_model::JsonObject;
use njord_model::style::Anchor;
use njord_symbology::WaterBelow;
use njord_symbology::layers::clearance_label;
use njord_symbology::layers::label::{self, Label, Sides, TextBox};

use crate::dangers::{DEPTH, Dangers, Hidden, SCALES, Seen};
use crate::tile_encoder::{Symbology, TileError, TileXyz, eligible, multi_polygon, symbolized};

/// The distance in screen pixels between two places of one clearance, on an object that is longer than two of
/// them. A phone is some 390 wide, so one that shows a stretch of a long cable shows its clearance too.
const SPACING: f64 = 256.0;
/// The same for a symbol and for a horizontal clearance, which matter less in sight of a vertical one.
const SYMBOL_SPACING: f64 = 512.0;
/// The same for a name.
const NAME_SPACING: f64 = 1024.0;
/// How far, in screen pixels, a horizontal clearance or a name goes to be beside another label of its objects.
const NEAR: f64 = 512.0;
/// How far around a tile its objects are looked for at first, as a part of its size.
const MARGIN: f64 = 1.0;
/// How far, in screen pixels each way, a clearance goes along its objects to be clear of others.
const FAR: f64 = 128.0;
/// The distance in screen pixels at which an object with another clearance no longer matters. A place is up to twice
/// [`FAR`] from the tile it could have been in, and what is this far from it is in the [`MARGIN`] of the tile.
const CLEAR: f64 = 240.0;
/// How far beyond a tile, in screen pixels, a danger can matter to the place of a clearance in it: a place is up to
/// twice [`FAR`] from the tile it could have been in, and a text up to some 160 long.
pub(crate) const DANGER_REACH: f64 = 448.0;
/// How far, in screen pixels each way, a text can reach from its place.
const TEXT_REACH: f64 = 176.0;
/// What MapLibre leaves free between two texts, in screen pixels. Their widths are for the longest unit anyway.
const PADDING: f64 = 4.0;
/// How many zooms deeper a client may stretch a tile, for which clearances wait.
const LATE: u32 = 6;
/// The same for more places on a long object, of which each zoom needs twice as many.
const LATE_PLACES: u32 = 3;
/// How far apart two objects may be that share a label.
///
/// Who passes under one deck of a bridge passes under the other, so those have one clearance when it is the same.
/// The pixels are for the pieces of one object on two charts, whose ends differ by what their scales can show.
fn gap(label: Label, layer: &str) -> Gap {
    let (meters, pixels) = match (label, layer) {
        // The spans with a name can have others without one between them.
        (Label::Name, _) => (100.0, 32.0),
        // Two dangers are two, but for the pieces of one.
        (Label::Symbol, "LOGPON") => (5.0, 2.0),
        _ => (50.0, 4.0),
    };
    Gap { meters, pixels }
}

/// Tile pixels to a screen pixel.
const PIXELS: f64 = 8.0;
/// The side in screen pixels of the squares in which [`places_near`] finds a place each.
const SQUARE: f64 = 16.0;
/// How far, in screen pixels, a text is from the symbol of an opening bridge or it covers that.
const SYMBOL_ROOM: f64 = 48.0;

/// A line or area that has labels.
struct Object {
    id: i64,
    chart: String,
    layer: String,
    props: JsonObject,
    /// WGS-84.
    geometry: Geometry,
    /// The whole of it in the pixels of the world.
    world: Geometry,
    /// The labels it has, and what it has to have in common with others to share each. Without any, a bridge or a
    /// cable is still one that the clearance of another could be read as that of.
    labels: Vec<(Label, String)>,
}

impl Object {
    fn new(
        symbology: &Symbology,
        t: TileXyz,
        whole: WholeFeature,
    ) -> Result<Option<Object>, TileError> {
        let props = symbolized(symbology, &whole.feature, WaterBelow::default())?;
        let layer = whole.feature.layer;
        let labels: Vec<_> = Label::ALL
            .iter()
            .filter_map(|l| Some((*l, l.shared_by(&layer, &props)?)))
            .collect();
        Ok(whole
            .feature
            .geometry
            .filter(|_| !labels.is_empty() || clearance_label::CLASSES.contains(&layer.as_str()))
            .map(|geometry| Object {
                id: whole.id,
                chart: whole.chart,
                world: to_world(&geometry, t.z),
                layer,
                props,
                geometry,
                labels,
            }))
    }

    fn shared_by(&self, label: Label) -> Option<&str> {
        let own = self.labels.iter().find(|(l, _)| *l == label)?;
        Some(&own.1)
    }

    /// Whether this object and `other` have one `label`, where each is drawn as `shapes` in the world of zoom `z`.
    fn shares(&self, other: &Object, label: Label, shapes: [&Geometry; 2], z: u32) -> bool {
        let one = self.shared_by(label);
        // A chart draws two log ponds only when there are two.
        let distinct =
            label == Label::Symbol && self.layer == "LOGPON" && self.chart == other.chart;
        one.is_some()
            && one == other.shared_by(label)
            && !distinct
            && gap(label, &self.layer).spans(shapes[0], shapes[1], z)
    }

    /// Where the objects that share a label with this one are.
    fn around(&self, z: u32) -> Vec<Rect> {
        let gaps = self.labels.iter().map(|(l, _)| gap(*l, &self.layer));
        let widest = gaps.fold(
            Gap {
                meters: 0.0,
                pixels: 0.0,
            },
            |a, b| Gap {
                meters: a.meters.max(b.meters),
                pixels: a.pixels.max(b.pixels),
            },
        );
        widest.around(&self.world, z)
    }
}

/// The objects in a tile that have labels, with all around it that decides where these go.
pub(crate) struct Found {
    objects: Objects,
    /// Those over them, largest scale first, which is also the order in which they cover each other.
    charts: Vec<ChartInfo>,
}

/// Reads what [`place`] needs for tile `t`.
///
/// # Errors
///
/// Returns [`TileError`] when a query fails, a prop cannot be encoded or a blocking task fails.
pub(crate) async fn find(
    db: &Db,
    symbology: Arc<Symbology>,
    t: TileXyz,
    include_restricted: bool,
) -> Result<Found, TileError> {
    let query = WholeFeatureQuery {
        layers: &label::CLASSES,
        zoom: t.z as i32,
        include_restricted,
    };
    let tile = Geometry::Polygon(TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 15));
    let Some(tile) = envelope(&tile) else {
        return Ok(Found {
            objects: Objects::default(),
            charts: Vec::new(),
        });
    };
    // A query costs more than what it finds, and with this margin few tiles need a second one.
    let margin = coord! { x: tile.width(), y: tile.height() } * MARGIN;
    let mut boxes = vec![Rect::new(tile.min() - margin, tile.max() + margin)];
    let mut searched: Vec<Rect> = Vec::new();
    let mut read: Vec<i64> = Vec::new();
    let mut objects = Objects::default();
    // First what is in the tile, then what shares a label with that, and so on.
    while !boxes.is_empty() {
        let found = db.find_whole_features(&boxes, query, &read).await?;
        read.extend(found.iter().map(|f| f.id));
        searched.append(&mut boxes);
        let sym = symbology.clone();
        (objects, boxes) = tokio::task::spawn_blocking(move || {
            for whole in found {
                objects.others.extend(Object::new(&sym, t, whole)?);
            }
            objects.start(&tile);
            let boxes = objects.follow(t.z);
            Ok::<_, TileError>((objects, boxes))
        })
        .await??;
        boxes.retain(|b| !searched.iter().any(|s| s.contains(b)));
    }
    if objects.followed.iter().all(|o| o.labels.is_empty()) {
        return Ok(Found {
            objects: Objects::default(),
            charts: Vec::new(),
        });
    }
    let bounds = objects
        .followed
        .iter()
        .filter_map(|o| envelope(&o.geometry));
    let around = Rect::new(tile.min() - margin, tile.max() + margin);
    let bounds = bounds.fold(around, |a, b| {
        let (low, high) = (a.min(), a.max());
        Rect::new(
            coord! { x: low.x.min(b.min().x), y: low.y.min(b.min().y) },
            coord! { x: high.x.max(b.max().x), y: high.y.max(b.max().y) },
        )
    });
    let mut charts = db
        .find_chart_info(&Geometry::Polygon(bounds.to_polygon()))
        .await?;
    charts.retain(|c| eligible(c, t.z, include_restricted));
    Ok(Found { objects, charts })
}

/// What has been read on the way from the objects in a tile to all that share a label with them.
#[derive(Default)]
struct Objects {
    /// The objects in the tile, and those that share a label with one of these.
    followed: Vec<Object>,
    /// Objects near them, of which it is not known yet whether they do.
    others: Vec<Object>,
    /// How many of the followed have had their surroundings answered by [`follow`](Self::follow).
    asked: usize,
}

impl Objects {
    /// Moves the others that are in `tile` (WGS-84) to the followed.
    fn start(&mut self, tile: &Rect) {
        let in_tile = |o: &mut Object| o.geometry.intersects(tile);
        let found = self.others.extract_if(.., in_tile);
        self.followed.extend(found);
    }

    /// Moves the others that share a label with a followed object to those, and answers where more may be.
    fn follow(&mut self, z: u32) -> Vec<Rect> {
        let mut next = 0;
        while next < self.followed.len() && !self.others.is_empty() {
            let one = &self.followed[next];
            let is_related = |other: &mut Object| {
                let shapes = [&one.world, &other.world];
                Label::ALL.iter().any(|l| one.shares(other, *l, shapes, z))
            };
            let related: Vec<Object> = self.others.extract_if(.., is_related).collect();
            self.followed.extend(related);
            next += 1;
        }
        let new = &self.followed[self.asked..];
        self.asked = self.followed.len();
        new.iter().flat_map(|o| o.around(z)).collect()
    }
}

/// The points of the tile layer [`label::LAYER`] in tile `t`: the props of each and its place in tile pixels. `dangers`
/// are those up to [`DANGER_REACH`] around the tile.
pub(crate) fn place(found: Found, dangers: &Dangers, t: TileXyz) -> Vec<(JsonObject, Point)> {
    let Found { objects, charts } = found;
    let is_other = |o: &Object| clearance_label::CLASSES.contains(&o.layer.as_str());
    let mut others = objects.others;
    others.retain(is_other);
    let mut objects = objects.followed;
    // Those that were not followed only keep clearances away. One that is not known here to share the label of a
    // followed object is of another clearance, or too far away to matter.
    let followed: BTreeSet<i64> = objects.iter().map(|o| o.id).collect();
    objects.append(&mut others);
    // Every tile has to see them in the same order.
    let rank: HashMap<&str, usize> = charts
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), i))
        .collect();
    objects.retain(|o| rank.contains_key(o.chart.as_str()));
    objects.sort_by_key(|o| (rank[o.chart.as_str()], o.id));
    let coverage: Vec<Option<(Rect, MultiPolygon)>> = charts
        .iter()
        .map(|c| Some((envelope(&c.covr)?, multi_polygon(&c.covr)?)))
        .collect();
    // An object is where no larger-scale chart is over it.
    let shapes: Vec<Option<Geometry>> = objects
        .iter()
        .map(|o| visible(&o.geometry, &coverage[..rank[o.chart.as_str()]]))
        .map(|shape| Some(to_world(&shape?, t.z)))
        .collect();

    let corner = coord! { x: t.x as f64, y: t.y as f64 } * TILE_SYSTEM.tile_size() as f64;
    let last = TILE_SYSTEM.tile_size() as f64 - 1.0;
    let tile = Rect::new(corner, corner + coord! { x: last, y: last });
    // What goes on each place, by the place, the index of the object and how many zooms later.
    let mut points: BTreeMap<_, BTreeMap<Label, (Sides, Option<Anchor>)>> = BTreeMap::new();
    let mut add = |own: &Standing, label: Label| {
        let (x, y) = (own.at.at.x as i64, own.at.at.y as i64);
        let point = points.entry((x, y, own.at.part, own.late)).or_default();
        point.insert(label, (own.sides, own.first));
    };
    let groups = Label::ALL.map(|label| {
        let mut groups = groups(&objects, &shapes, label, t.z);
        groups.retain(|group| group.iter().any(|i| followed.contains(&objects[*i].id)));
        groups
    });
    let places = |label: Label, spacing: f64, window: Rect| -> Vec<(LabelPlace, Vec<usize>)> {
        let of_label = groups[label as usize].iter();
        let of_group = |group: &Vec<usize>| {
            let parts: Vec<&Geometry> = group.iter().filter_map(|i| shapes[*i].as_ref()).collect();
            let found = label_places(&parts, spacing, window).into_iter();
            let found = found.map(|p| LabelPlace {
                part: group[p.part],
                ..p
            });
            found.map(|p| (p, group.clone())).collect::<Vec<_>>()
        };
        of_label.flat_map(of_group).collect()
    };
    // Two labels of the same objects go to one place where they can: a horizontal clearance is under the vertical
    // one, and a name is beside them. The place can be in the next tile, which has to see the same.
    let near = NEAR * PIXELS;
    let grown = |by: f64| {
        let by = coord! { x: by, y: by };
        Rect::new(tile.min() - by, tile.max() + by)
    };
    let areas = std::iter::zip(&charts, &coverage);
    let areas: Vec<_> = areas.map(|(c, a)| (c.name.as_str(), a.as_ref())).collect();
    let mut surroundings = Surroundings {
        objects: &objects,
        shapes: &shapes,
        dangers: dangers.seen(&areas),
        texts: Vec::new(),
        clearances: std::iter::zip(&objects, &shapes)
            .map(|(object, shape)| own_text(object, shape.as_ref()?))
            .collect(),
    };
    // A clearance can move into the tile from this far, and first a horizontal one to a vertical one.
    let far = (FAR + SQUARE) * PIXELS;
    let reach = grown(far);
    let vertical = places(Label::Vertical, SPACING, grown(2.0 * near + far));
    let symbols = places(Label::Symbol, SYMBOL_SPACING, grown(2.0 * near + far));
    for (place, _) in &symbols {
        add(&Standing::at(*place), Label::Symbol);
    }
    // Where the vertical clearances go from the places in the middle, for the horizontal ones to go with them.
    let mut moved: HashMap<(i64, i64, usize), (LabelPlace, u32)> = HashMap::new();
    let mut standing: Vec<(LabelPlace, Vec<usize>)> = Vec::new();
    let mut texts = Vec::new();
    let key = |p: &LabelPlace| (p.at.x as i64, p.at.y as i64, p.part);
    for (place, group) in &vertical {
        if !reach.intersects(&place.at) {
            continue;
        }
        let has_symbol = symbols.iter().any(|(s, _)| s.at == place.at);
        if let Some(own) = surroundings.clear(Label::Vertical, place, group, has_symbol) {
            moved.insert(key(place), (own.at, own.late));
            standing.push((own.at, group.clone()));
            add(&own, Label::Vertical);
            texts.extend(own.text.map(|text| (own.at.at, text)));
        }
    }
    surroundings.texts = texts;
    let mut texts = Vec::new();
    for (place, group) in places(Label::Horizontal, SYMBOL_SPACING, grown(near + far)) {
        let beside = nearest(&place, &group, &[&vertical]);
        let place = beside.unwrap_or(place);
        if !reach.intersects(&place.at) {
            continue;
        }
        // Under the vertical one if it can be read there, and never before that, whose room it would take.
        let first = moved.get(&key(&place));
        let under = first.and_then(|(at, _)| surroundings.stands(Label::Horizontal, at, &group));
        let own = under.filter(|own| first.is_some_and(|(_, late)| own.late <= *late));
        let own = match own {
            Some(under) if under.hidden == Hidden::default() => Some(under),
            under => {
                let other = surroundings.clear(Label::Horizontal, &place, &group, false);
                let is_better = |other: &Standing| {
                    let under = under.as_ref();
                    under.is_none_or(|u| other.late <= u.late && other.hidden < u.hidden)
                };
                other.filter(is_better).or(under)
            }
        };
        if let Some(mut own) = own {
            own.late = own.late.max(first.map_or(0, |(_, late)| *late));
            if own.late == 0 {
                let Some(late) = surroundings.off_dangers(&own) else {
                    continue;
                };
                own.late = late;
                own.text = own.text.filter(|_| late == 0);
            }
            add(&own, Label::Horizontal);
            texts.extend(own.text.map(|text| (own.at.at, text)));
        }
    }
    surroundings.texts.append(&mut texts);
    for (place, group) in places(Label::Name, NAME_SPACING, grown(near)) {
        let beside = nearest(&place, &group, &[&vertical, &symbols]);
        let place = beside.unwrap_or(place);
        if tile.intersects(&place.at)
            && let Some(first) = surroundings.name_side(&place, &group)
        {
            let own = Standing {
                first,
                ..Standing::at(place)
            };
            add(&own, Label::Name);
        }
    }
    // On a stretched tile the places are farther apart, and a long object needs more of them.
    let mut earlier = vertical;
    earlier.append(&mut standing);
    for late in 1..=LATE_PLACES {
        let spacing = SPACING / f64::from(1_u32 << late);
        let found: Vec<_> = places(Label::Vertical, spacing, grown(SPACING * PIXELS))
            .into_iter()
            .filter(|(place, group)| {
                !earlier
                    .iter()
                    .any(|(p, of)| of == group && distance(p, place) < 0.6 * spacing * PIXELS)
            })
            .collect();
        for (place, group) in &found {
            if tile.intersects(&place.at)
                && let Some(own) = surroundings.stands(Label::Vertical, place, group)
                && own.late <= late
            {
                add(&Standing { late, ..own }, Label::Vertical);
            }
        }
        earlier.extend(found);
    }
    points
        .into_iter()
        .filter_map(|((x, y, part, late), labels)| {
            let at = coord! { x: x as f64, y: y as f64 };
            if !tile.intersects(&at) {
                return None;
            }
            let object = &objects[part];
            let mut props = object.props.clone();
            props.insert("NAME".into(), object.chart.clone().into());
            for (label, (sides, _)) in &labels {
                label::keep_to(&mut props, *label, *sides);
            }
            let is_shown = late == 0 || label::wait_for(&mut props, t.z + late);
            is_shown.then(|| {
                let labels = labels.into_iter().map(|(label, (_, first))| (label, first));
                (
                    label::point(&object.layer, props, labels),
                    Point(at - corner),
                )
            })
        })
        .collect()
}

/// The distance between two places in world pixels.
fn distance(a: &LabelPlace, b: &LabelPlace) -> f64 {
    (a.at.x - b.at.x).hypot(a.at.y - b.at.y)
}

/// The nearest of the places of other labels that is on an object of `group` and within [`NEAR`] of `place`.
fn nearest(
    place: &LabelPlace,
    group: &[usize],
    of: &[&Vec<(LabelPlace, Vec<usize>)>],
) -> Option<LabelPlace> {
    of.iter()
        .flat_map(|places| places.iter().map(|(p, _)| *p))
        .filter(|p| group.contains(&p.part) && distance(p, place) <= NEAR * PIXELS)
        .min_by(|a, b| distance(a, place).total_cmp(&distance(b, place)))
}

/// Where a label can stand.
struct Standing {
    at: LabelPlace,
    /// How many zooms after the tile's it is shown.
    late: u32,
    sides: Sides,
    /// The side to try first, where that matters.
    first: Option<Anchor>,
    /// The box it takes up there, when it is shown at the zoom of the tile.
    text: Option<TextBox>,
    hidden: Hidden,
}

impl Standing {
    /// At a place where every side is as good.
    fn at(at: LabelPlace) -> Standing {
        Standing {
            at,
            late: 0,
            sides: Sides::Beside,
            first: None,
            text: None,
            hidden: Hidden::default(),
        }
    }
}

/// The objects around the clearances, among which each has to be read as that of its own.
///
/// A clearance that is taken for that of a lower bridge is a danger, and one taken for that of a higher one is not. So
/// one never stands where it can reach an object with a lower one, whichever way the map is turned: it goes along
/// its own object to where that is farther away, or waits for a zoom at which it is. The lowest of all is always
/// shown.
///
/// As far as that leaves it a choice of places and sides, it has the one where it hides the fewest dangers. A vertical
/// one never waits for these, because a clearance that is not there is a danger too.
struct Surroundings<'a> {
    objects: &'a [Object],
    shapes: &'a [Option<Geometry>],
    dangers: Seen,
    /// The places and boxes of the texts that go first.
    texts: Vec<(Coord, TextBox)>,
    /// Where the vertical clearance of each object would be if nothing else were there; `None` for one without, and for
    /// one so long that this is not known from the object alone.
    clearances: Vec<Option<(Coord, TextBox)>>,
}

/// The place and box of the vertical clearance of `object`, drawn as `shape`, in the middle of it.
fn own_text(object: &Object, shape: &Geometry) -> Option<(Coord, TextBox)> {
    object.shared_by(Label::Vertical)?;
    let bounds = shape.bounding_rect()?;
    if bounds.width().max(bounds.height()) > SPACING * PIXELS {
        return None;
    }
    let place = label_places(&[shape], SPACING, bounds).into_iter().next()?;
    let has_both = object.shared_by(Label::Horizontal).is_some();
    let sides = Sides::On.boxes(Label::Vertical, &object.props, has_both);
    let mut text = sides.first()?.1;
    text.from[1] -= PADDING;
    text.to[1] += PADDING;
    Some((place.at, text))
}

/// Whether the texts of two places meet at some zoom until the tiles of the next one are shown.
fn overlap((at, text): (Coord, TextBox), (other_at, other): (Coord, TextBox)) -> bool {
    let away = (other_at - at) / PIXELS;
    SCALES.iter().any(|scale| {
        let away = away * *scale;
        text.from[0] < away.x + other.to[0]
            && away.x + other.from[0] < text.to[0]
            && text.from[1] < away.y + other.to[1]
            && away.y + other.from[1] < text.to[1]
    })
}

impl Surroundings<'_> {
    /// The best place for the clearance that `group` shares, `from` its own along the objects. `None` when it is
    /// not shown however far the tile is stretched. With `has_symbol` a symbol is at `from`, which the text should
    /// not cover.
    fn clear(
        &self,
        label: Label,
        from: &LabelPlace,
        group: &[usize],
        has_symbol: bool,
    ) -> Option<Standing> {
        let near = self.dangers.near(from.at, FAR + SQUARE + TEXT_REACH);
        let own = self.look(label, from, group, &near);
        let is_beside = |look: &Look| look.sides == Sides::Beside;
        if is_beside(&own) && own.hidden == Hidden::default() {
            return own.standing(*from);
        }
        let parts: Vec<&Geometry> = group
            .iter()
            .filter_map(|i| self.shapes[*i].as_ref())
            .collect();
        let places = places_near(&parts, from.at, FAR);
        let places = places.into_iter().filter_map(|p| {
            // Two parts of one group are drawn over each other where charts meet; the first is as good.
            let part = *group.get(p.part)?;
            Some(LabelPlace { part, ..p })
        });
        let rank = |place: &LabelPlace, look: &Look| {
            let is_on_symbol =
                has_symbol && !is_beside(look) && distance(place, from) < SYMBOL_ROOM * PIXELS;
            (
                look.late,
                look.late_for_all,
                look.hidden,
                is_on_symbol,
                (distance(place, from) / PIXELS).round() as i64,
            )
        };
        let mut best = (rank(from, &own), *from, own);
        for place in places {
            let look = self.look(label, &place, group, &near);
            let order = rank(&place, &look);
            if order < best.0 {
                best = (order, place, look);
            }
        }
        let (_, place, look) = best;
        look.standing(place)
    }

    /// How the clearance stands at `place` itself; `None` when it does not at any zoom.
    fn stands(&self, label: Label, place: &LabelPlace, group: &[usize]) -> Option<Standing> {
        let near = self.dangers.near(place.at, TEXT_REACH);
        self.look(label, place, group, &near).standing(*place)
    }

    /// After how many zooms a horizontal clearance hides no danger but piles; `None` when it always does. S-52 draws no
    /// such clearance, so unlike a vertical one it waits for that.
    fn off_dangers(&self, own: &Standing) -> Option<u32> {
        let near = self.dangers.near(own.at.at, TEXT_REACH);
        let is_free = |late: u32, text: TextBox| {
            let hidden = near.under(text, own.at.at, late, DEPTH);
            hidden.hazards + hidden.soundings == 0
        };
        if own.text.is_none_or(|text| is_free(0, text)) {
            return Some(0);
        }
        // A late text is on the first side only.
        let props = &self.objects[own.at.part].props;
        let sides = own.sides.boxes(Label::Horizontal, props, true);
        let (_, text) = *sides.first()?;
        (1..=LATE).find(|late| is_free(*late, text))
    }

    /// The side of `place` that the name of a bridge has to be on so that it is not read as that of another: it
    /// meets no bridge with another name and is not nearer to one. `Some(None)` when every side will do, and `None` when
    /// none does. The bridge then has its name when the map is closer.
    fn name_side(&self, place: &LabelPlace, group: &[usize]) -> Option<Option<Anchor>> {
        let own = &self.objects[place.part];
        if own.layer != "BRIDGE" {
            return Some(None);
        }
        let own_name = own.shared_by(Label::Name);
        let shapes = std::iter::zip(self.objects, self.shapes);
        let others: Vec<&Geometry> = shapes
            .filter(|(o, _)| o.layer == "BRIDGE" && o.shared_by(Label::Name).is_some())
            .filter(|(o, _)| o.shared_by(Label::Name) != own_name)
            .filter_map(|(_, shape)| shape.as_ref())
            .filter(|shape| {
                Euclidean.distance(&Point(place.at), *shape) < 2.0 * TEXT_REACH * PIXELS
            })
            .collect();
        if others.is_empty() {
            return Some(None);
        }
        let own_shapes = || group.iter().filter_map(|i| self.shapes[*i].as_ref());
        let is_own = |text: &TextBox| {
            SCALES.iter().all(|scale| {
                let at = |[x, y]: [f64; 2]| place.at + coord! { x: x, y: y } * (PIXELS / scale);
                let text = Rect::new(at(text.from), at(text.to));
                let middle = Point(text.center());
                let away = own_shapes().map(|s| Euclidean.distance(&middle, s));
                let away = away.fold(f64::INFINITY, f64::min);
                others.iter().all(|other| {
                    !other.intersects(&text) && away < Euclidean.distance(&middle, *other)
                })
            })
        };
        let near = self.dangers.near(place.at, TEXT_REACH);
        let sides = label::name_boxes(&own.props);
        let count = sides.len();
        let free: Vec<_> = sides.into_iter().filter(|(_, t)| is_own(t)).collect();
        if free.len() == count {
            return Some(None);
        }
        let hides = |text: &TextBox| {
            (
                self.meets(place.at, *text),
                near.under(*text, place.at, 0, DEPTH),
            )
        };
        let best = free.into_iter().min_by_key(|(_, text)| hides(text))?;
        Some(Some(best.0))
    }

    /// How many of the texts that go first a `text` at a place meets.
    fn meets(&self, at: Coord, text: TextBox) -> usize {
        let own = (at, text);
        self.texts
            .iter()
            .filter(|other| overlap(own, **other))
            .count()
    }

    /// Whether an object without a clearance could be taken for one that `label` of `group` is about. The next span of
    /// the same bridge could too, and rightly.
    fn may_be_meant(&self, label: Label, object: usize, group: &[usize]) -> bool {
        let layer = self.objects[object].layer.as_str();
        let has_kind = match label {
            Label::Horizontal => ["BRIDGE", "GATCON"].contains(&layer),
            _ => layer != "GATCON",
        };
        let touches = |i: &usize| match (&self.shapes[*i], &self.shapes[object]) {
            (Some(own), Some(other)) => {
                gap(label, layer).pixels * PIXELS > Euclidean.distance(own, other)
            }
            _ => false,
        };
        has_kind && !group.iter().any(touches)
    }

    /// What is around `place`, of the dangers those among `near`.
    fn look(&self, label: Label, place: &LabelPlace, group: &[usize], near: &Seen) -> Look {
        let props = &self.objects[place.part].props;
        let order = |o: &Object| match label {
            Label::Horizontal => clearance_label::horizontal_order(&o.props),
            _ => clearance_label::vertical_order(&o.props),
        };
        let own = &self.objects[place.part];
        let own_order = order(own);
        let own_text = own.shared_by(label);
        let own_shapes = || group.iter().filter_map(|i| self.shapes[*i].as_ref());
        // How far an object with a lower clearance is, one with another, and one whose clearance no chart has.
        let (mut lower, mut other, mut unknown) = (CLEAR, CLEAR, CLEAR);
        let mut others_texts: Vec<(Coord, TextBox)> = Vec::new();
        let point = Point(place.at);
        for (i, object) in self.objects.iter().enumerate() {
            let Some(shape) = self.shapes[i].as_ref().filter(|_| !group.contains(&i)) else {
                continue;
            };
            let of_object = order(object);
            if of_object.is_some() && object.shared_by(label) == own_text {
                continue;
            }
            let bounds = shape.bounding_rect();
            let is_near = |b: Rect| {
                let far = CLEAR * PIXELS;
                b.min().x - far <= place.at.x
                    && place.at.x <= b.max().x + far
                    && b.min().y - far <= place.at.y
                    && place.at.y <= b.max().y + far
            };
            if !bounds.is_some_and(is_near) {
                continue;
            }
            let away = Euclidean.distance(&point, shape) / PIXELS;
            match of_object {
                None if away < unknown && self.may_be_meant(label, i, group) => unknown = away,
                None => {}
                Some(of_object) => {
                    other = other.min(away);
                    if label == Label::Vertical {
                        others_texts.extend(self.clearances[i].filter(|(at, _)| {
                            // One this close waits, or goes along its object.
                            let needed = Sides::On.needs(label, &object.props) * PIXELS;
                            let away = |own: &Geometry| Euclidean.distance(&Point(*at), own);
                            let is_lower = own_order.is_some_and(|own| of_object < own);
                            is_lower || own_shapes().all(|own| away(own) >= needed)
                        }));
                    }
                    if own_order.is_some_and(|own| of_object < own) {
                        lower = lower.min(away);
                    }
                }
            }
        }
        // No clearance waits because of one that nobody knows, but it goes away from there if it can.
        other = other.min(unknown);
        let needed = Sides::On.needs(label, props);
        let after = |away: f64| {
            (0..=LATE)
                .find(|late| away * f64::from(1_u32 << late) >= needed)
                .unwrap_or(LATE + 1)
        };
        let late = after(lower);
        let sides = Sides::at(label, props, other).unwrap_or(Sides::On);
        let has_both = own.shared_by(Label::Horizontal).is_some();
        let hides = |text: TextBox| {
            let mut hidden = near.under(text, place.at, late.min(LATE), DEPTH);
            hidden.hazards += self.meets(place.at, text);
            // Another clearance that has no room is hidden too.
            let others = others_texts.iter();
            hidden.hazards += others.filter(|o| overlap((place.at, text), **o)).count();
            hidden
        };
        let boxes = sides.boxes(label, props, has_both).into_iter();
        let boxes = boxes.map(|(side, text)| (hides(text), side, text));
        // The first of equals. One that waits has no other: the map is so close by then that few dangers are near.
        let best = boxes
            .take(if late == 0 { usize::MAX } else { 1 })
            .reduce(|a, b| if b.0 < a.0 { b } else { a });
        let (hidden, side, text) = best.map_or_else(Default::default, |(hides, side, text)| {
            (hides, Some(side), Some(text))
        });
        let is_alone = near.is_empty() && self.texts.is_empty() && others_texts.is_empty();
        let matters = late == 0 && !is_alone;
        Look {
            late,
            late_for_all: after(other),
            sides,
            first: side.filter(|_| matters),
            text: text.filter(|_| late == 0),
            hidden,
        }
    }
}

/// What is around a place of a clearance.
struct Look {
    /// After how many zooms no object with a lower clearance is in its reach; more than [`LATE`] when never.
    late: u32,
    /// The same for objects with any other clearance.
    late_for_all: u32,
    /// The sides it can have by then.
    sides: Sides,
    /// The one of them where it hides the fewest dangers, where there are some.
    first: Option<Anchor>,
    /// The box it takes up there, when it does not wait.
    text: Option<TextBox>,
    hidden: Hidden,
}

impl Look {
    fn standing(&self, at: LabelPlace) -> Option<Standing> {
        (self.late <= LATE).then_some(Standing {
            at,
            late: self.late,
            sides: self.sides,
            first: self.first,
            text: self.text,
            hidden: self.hidden,
        })
    }
}

/// The part of a line or area outside of all of `covers`, each of which is with its bounds; `None` when they
/// hide it.
fn visible(geometry: &Geometry, covers: &[Option<(Rect, MultiPolygon)>]) -> Option<Geometry> {
    let mut left = geometry.clone();
    for (bounds, cover) in covers.iter().flatten() {
        if !left.bounding_rect()?.intersects(bounds) {
            continue;
        }
        left = match left {
            Geometry::LineString(line) => cover.clip(&MultiLineString(vec![line]), true).into(),
            Geometry::MultiLineString(lines) => cover.clip(&lines, true).into(),
            area => match multi_polygon(&area).and_then(|a| difference(&a, cover)) {
                Some(rest) => rest.into(),
                None => area,
            },
        };
    }
    // One line is labeled half way along it.
    if let Geometry::MultiLineString(lines) = &mut left
        && lines.0.len() == 1
    {
        left = lines.0.remove(0).into();
    }
    (!is_empty(&left)).then_some(left)
}

/// The objects that share a `label`, by index, with those that share it with them and so on. An object that
/// shares it with no other is a group of its own.
fn groups(
    objects: &[Object],
    shapes: &[Option<Geometry>],
    label: Label,
    z: u32,
) -> Vec<Vec<usize>> {
    let mut left: Vec<usize> = (0..objects.len())
        .filter(|i| shapes[*i].is_some() && objects[*i].shared_by(label).is_some())
        .collect();
    let shares = |a: usize, b: usize| {
        let (Some(of_a), Some(of_b)) = (&shapes[a], &shapes[b]) else {
            return false;
        };
        objects[a].shares(&objects[b], label, [of_a, of_b], z)
    };
    let mut groups = Vec::new();
    while !left.is_empty() {
        let mut group = vec![left.remove(0)];
        let mut next = 0;
        while next < group.len() {
            let one = group[next];
            group.extend(left.extract_if(.., |other| shares(one, *other)));
            next += 1;
        }
        // The order of the search depends on nothing but the objects, yet the sorted one is easier to follow.
        group.sort_unstable();
        groups.push(group);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    use geo_types::line_string;
    use njord_db::{ChartFeature, Danger};
    use njord_symbology::{ColorLibrary, LayerFactory, SymbologyConfig};
    use serde_json::{Value, json};

    const Z: u32 = 14;
    /// Degrees of longitude to a screen pixel.
    const PIXEL: f64 = 360.0 / 16384.0 / 512.0;

    /// A line from `x0` to `x1`, in screen pixels east of the middle of the tile this one is in.
    struct Span<'a>(&'a str, &'a str, f64, f64, f64, Value);

    fn chart(name: &str, x0: f64, x1: f64) -> ChartInfo {
        let covr = Rect::new((x0 * PIXEL, -0.1), (x1 * PIXEL, 0.1));
        ChartInfo {
            name: name.into(),
            scale: 10_000,
            zoom: 12,
            covr: Geometry::Polygon(covr.to_polygon()),
            restricted: false,
            producer: None,
        }
    }

    fn tile(x: i64) -> TileXyz {
        TileXyz {
            z: Z,
            x: 8192 + x,
            y: 8191,
        }
    }

    /// The labels in tile `t` of `spans`, each a chart, a class, its ends, its distance up from the equator and its
    /// props: the west to east place in screen pixels, the clearances drawn and which labels.
    fn found(charts: &[ChartInfo], spans: &[Span], t: TileXyz) -> Vec<(f64, JsonObject)> {
        found_among(charts, spans, &[], t)
    }

    /// As [`found`] with dangers around, each a class and a place as those of the spans.
    fn found_among(
        charts: &[ChartInfo],
        spans: &[Span],
        dangers: &[(&str, f64, f64)],
        t: TileXyz,
    ) -> Vec<(f64, JsonObject)> {
        let symbology = Symbology {
            layers: LayerFactory::new(SymbologyConfig::default(), ColorLibrary::default()),
            enumerated: HashSet::new(),
        };
        let mut objects = Objects::default();
        for (id, Span(chart, layer, x0, x1, y, props)) in spans.iter().enumerate() {
            let y = (y + 100.0) * PIXEL;
            let line = line_string![(x: x0 * PIXEL, y: y), (x: x1 * PIXEL, y: y)];
            let whole = WholeFeature {
                id: id as i64,
                chart: (*chart).into(),
                feature: ChartFeature {
                    layer: (*layer).into(),
                    props: props.as_object().unwrap().clone(),
                    geometry: Some(line.into()),
                    associated_layer_names: Vec::new(),
                    below_scale: false,
                },
            };
            objects
                .followed
                .extend(Object::new(&symbology, t, whole).unwrap());
        }
        let found = Found {
            objects,
            charts: charts.to_vec(),
        };
        let of_danger = |(layer, x, y): &(&str, f64, f64)| {
            let at = coord! { x: x * PIXEL, y: (y + 100.0) * PIXEL };
            Danger {
                chart: charts[0].name.clone(),
                layer: (*layer).into(),
                bounds: Rect::new(at, at),
            }
        };
        let dangers = Dangers::new(dangers.iter().map(of_danger).collect(), t.z);
        let mut found: Vec<_> = place(found, &dangers, t)
            .into_iter()
            .map(|(props, at)| (at.x() / 8.0 + (t.x - 8192) as f64 * 512.0, props))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found
    }

    /// As [`found`], those that are shown at the zoom of the tile.
    fn shown(charts: &[ChartInfo], spans: &[Span], t: TileXyz) -> Vec<(f64, JsonObject)> {
        let mut found = found(charts, spans, t);
        found.retain(|(_, p)| !p.contains_key("_SZ"));
        found
    }

    /// What each label reads: its place, vertical and horizontal clearance and name.
    fn read(labels: &[(f64, JsonObject)]) -> Vec<(f64, Value, Value, Value)> {
        let text = |p: &JsonObject, label: Label, key: &str| {
            let is_drawn = p.contains_key(label.prop());
            if is_drawn {
                p[key].clone()
            } else {
                Value::Null
            }
        };
        labels
            .iter()
            .map(|(x, p)| {
                (
                    x.round(),
                    text(p, Label::Vertical, "VERCLR"),
                    text(p, Label::Horizontal, "HORCLR"),
                    text(p, Label::Name, "OBJNAM"),
                )
            })
            .collect()
    }

    /// Two decks of three spans, 2 pixels from each other. Each clearance that differs from its neighbors is there,
    /// the horizontal one once, and the name with them.
    #[test]
    fn the_spans_of_a_bridge_share_what_is_the_same() {
        let span = |x0, x1, y, vertical: f64| {
            let props = json!({"VERCLR": vertical, "HORCLR": 834.2, "OBJNAM": "Narrows"});
            Span("ONE", "BRIDGE", x0, x1, y, props)
        };
        let deck = |y| {
            [
                span(100.0, 140.0, y, 48.7),
                span(140.0, 240.0, y, 54.8),
                span(240.0, 280.0, y, 40.0),
            ]
        };
        let spans: Vec<Span> = deck(0.0).into_iter().chain(deck(2.0)).collect();
        assert_eq!(
            read(&shown(&[chart("ONE", 0.0, 512.0)], &spans, tile(0))),
            [
                (120.0, json!(48.7), Value::Null, Value::Null),
                (190.0, json!(54.8), json!(834.2), json!("Narrows")),
                (260.0, json!(40.0), Value::Null, Value::Null),
            ]
        );
    }

    /// A clearance with its place, the zoom it waits for and whether it has to stay on its object.
    fn clearances(labels: &[(f64, JsonObject)], of: f64) -> Vec<(f64, Option<i64>, bool)> {
        let of_object = labels.iter().filter(|(_, p)| p["VERCLR"] == json!(of));
        of_object
            .map(|(x, p)| {
                (
                    x.round(),
                    p.get("_SZ").and_then(Value::as_i64),
                    p.contains_key("_ON"),
                )
            })
            .collect()
    }

    /// Of two bridges beside each other the higher one waits until its clearance cannot reach the lower, and the
    /// lower one never does. Far from each other both are free.
    #[test]
    fn a_higher_clearance_is_never_on_a_lower_bridge() {
        let bridge = |y, clearance: f64| {
            Span(
                "ONE",
                "BRIDGE",
                100.0,
                160.0,
                y,
                json!({"VERCLR": clearance}),
            )
        };
        let charts = [chart("ONE", 0.0, 512.0)];
        let at = |away: f64| {
            let labels = found(&charts, &[bridge(0.0, 9.0), bridge(away, 20.0)], tile(0));
            let first = |of| clearances(&labels, of)[0];
            (first(9.0), first(20.0))
        };
        assert_eq!(at(150.0), ((130.0, None, false), (130.0, None, false)));
        assert_eq!(at(60.0), ((130.0, None, true), (130.0, None, true)));
        assert_eq!(at(25.0), ((130.0, None, true), (130.0, Some(15), true)));
        assert_eq!(at(6.0), ((130.0, None, true), (130.0, Some(17), true)));
    }

    /// A cable that crosses a lower one has its clearance where they are apart, and one that has a lower one along all
    /// of it has none.
    #[test]
    fn a_clearance_goes_along_its_object() {
        let line = |x0, x1, y, clearance: f64| {
            Span("ONE", "CBLOHD", x0, x1, y, json!({"VERCLR": clearance}))
        };
        let charts = [chart("ONE", 0.0, 512.0)];
        let part = line(180.0, 220.0, 0.0, 9.0);
        let labels = shown(&charts, &[line(100.0, 300.0, 0.0, 20.0), part], tile(0));
        let own = clearances(&labels, 20.0);
        assert_eq!(own.len(), 1);
        assert!(
            (40.0..=100.0).contains(&(own[0].0 - 200.0).abs()),
            "{own:?}"
        );
        let same = [line(100.0, 300.0, 0.0, 20.0), line(100.0, 300.0, 0.0, 9.0)];
        let labels = found(&charts, &same, tile(0));
        assert_eq!(clearances(&labels, 20.0), []);
        assert!(clearances(&labels, 9.0).contains(&(200.0, None, true)));
    }

    /// The side of a clearance and its place are where it hides the least, but one that has no such place is there all
    /// the same.
    #[test]
    fn a_clearance_goes_off_a_danger() {
        let charts = [chart("ONE", 0.0, 512.0)];
        let long = |x0, x1| [Span("ONE", "BRIDGE", x0, x1, 0.0, json!({"VERCLR": 9.0}))];
        let one = |spans: &[Span], dangers: &[(&str, f64, f64)]| {
            let found = found_among(&charts, spans, dangers, tile(0));
            let now: Vec<_> = found
                .into_iter()
                .filter(|(_, p)| !p.contains_key("_SZ"))
                .collect();
            assert_eq!(now.len(), 1, "{now:?}");
            (now[0].0.round(), now[0].1["_TV"].clone())
        };
        let number = |side: Anchor| json!(1 + label_number(side));
        assert_eq!(one(&long(200.0, 300.0), &[]), (250.0, json!(0)));
        // The first side is the upper right one.
        let above = [("SOUNDG", 280.0, 12.0)];
        assert_eq!(
            one(&long(200.0, 300.0), &above),
            (250.0, number(Anchor::TopLeft))
        );
        let all_around: Vec<(&str, f64, f64)> = {
            let xs = (150..=350).step_by(20);
            xs.flat_map(|x| [-20.0, 0.0, 20.0].map(|y| ("OBSTRN", x as f64, y)))
                .collect()
        };
        // Dangers on every side of the middle, and none at the ends.
        let (at, _) = one(&long(20.0, 480.0), &all_around);
        assert!((at - 250.0).abs() > 80.0, "{at}");
        assert_eq!(one(&long(245.0, 255.0), &all_around).0, 250.0);
    }

    /// A horizontal clearance waits where it would hide a danger, but not for a pile, and the vertical one never does.
    #[test]
    fn a_horizontal_clearance_gives_way_to_a_danger() {
        let charts = [chart("ONE", 0.0, 512.0)];
        let props = json!({"VERCLR": 9.0, "HORCLR": 45.0});
        let spans = [Span("ONE", "BRIDGE", 245.0, 255.0, 0.0, props)];
        let zooms = |class: &str| {
            let dangers: Vec<_> = (150..=350)
                .step_by(10)
                .flat_map(|x| [-20.0, -10.0, 0.0, 10.0, 20.0].map(|y| (class, x as f64, y)))
                .collect();
            let labels = found_among(&charts, &spans, &dangers, tile(0));
            let zoom = |label: Label| {
                let point = labels.iter().find(|(_, p)| p.contains_key(label.prop()));
                point.map(|(_, p)| p.get("_SZ").and_then(Value::as_i64))
            };
            (zoom(Label::Vertical), zoom(Label::Horizontal))
        };
        assert_eq!(zooms("PILPNT"), (Some(None), Some(None)));
        for class in ["OBSTRN", "SOUNDG"] {
            let (vertical, horizontal) = zooms(class);
            assert_eq!(vertical, Some(None), "{class}");
            assert_ne!(horizontal, Some(None), "{class}");
        }
    }

    /// Neither a danger nor a pile brings a clearance to where it is read as that of a lower bridge, or makes it wait.
    #[test]
    fn a_danger_comes_after_a_lower_clearance() {
        let charts = [chart("ONE", 0.0, 512.0)];
        let bridge = |y, clearance: f64| {
            Span(
                "ONE",
                "BRIDGE",
                100.0,
                160.0,
                y,
                json!({"VERCLR": clearance}),
            )
        };
        let spans = [bridge(0.0, 9.0), bridge(60.0, 20.0)];
        for class in ["OBSTRN", "SOUNDG", "PILPNT"] {
            let dangers: Vec<_> = (60..=200)
                .step_by(10)
                .flat_map(|x| [-20.0, 0.0, 20.0, 40.0, 60.0, 80.0].map(|y| (class, x as f64, y)))
                .collect();
            let labels = found_among(&charts, &spans, &dangers, tile(0));
            for of in [9.0, 20.0] {
                let own = clearances(&labels, of);
                assert!(matches!(own[..], [(_, None, true)]), "{class} {own:?}");
            }
        }
    }

    /// A pile gives way to a depth, and a chart over that of a danger hides it.
    #[test]
    fn dangers_have_a_weight() {
        let charts = [chart("ONE", 0.0, 512.0)];
        let span = [Span(
            "ONE",
            "BRIDGE",
            245.0,
            255.0,
            0.0,
            json!({"VERCLR": 9.0}),
        )];
        // At each side but two is a depth, and at one of these a pile.
        let dangers = [
            ("SOUNDG", 280.0, 16.0),
            ("SOUNDG", 280.0, -16.0),
            ("SOUNDG", 220.0, 16.0),
            ("PILPNT", 220.0, -16.0),
        ];
        let found = found_among(&charts, &span, &dangers, tile(0));
        assert_eq!(found[0].1["_TV"], json!(1 + label_number(Anchor::TopRight)));
    }

    fn label_number(side: Anchor) -> usize {
        let order = [
            Anchor::Center,
            Anchor::Left,
            Anchor::Right,
            Anchor::Top,
            Anchor::Bottom,
            Anchor::TopLeft,
            Anchor::TopRight,
            Anchor::BottomLeft,
            Anchor::BottomRight,
        ];
        order.iter().position(|s| *s == side).unwrap()
    }

    /// The name of a bridge is on no other bridge with a name and not nearer to one, or it is not there.
    #[test]
    fn a_name_is_on_the_side_of_its_own_bridge() {
        let charts = [chart("ONE", 0.0, 512.0)];
        let bridge =
            |x, y, name: &str| Span("ONE", "BRIDGE", x, x + 6.0, y, json!({"OBJNAM": name}));
        let name = |spans: &[Span]| {
            let labels = shown(&charts, spans, tile(0));
            let own = labels.into_iter().find(|(_, p)| p["OBJNAM"] == "Old");
            own.map(|(_, p)| p["_TN"].clone())
        };
        let own = || bridge(250.0, 0.0, "Old");
        let number = |side: Anchor| json!(1 + label_number(side));
        assert_eq!(name(&[own()]), Some(json!(0)));
        assert_eq!(name(&[own(), bridge(20.0, 0.0, "New")]), Some(json!(0)));
        // To the left of it the text is on the right side of its place, away from the other.
        assert_eq!(
            name(&[own(), bridge(200.0, 0.0, "New")]),
            Some(number(Anchor::Left))
        );
        assert_eq!(
            name(&[own(), bridge(300.0, 0.0, "New")]),
            Some(number(Anchor::Right))
        );
        let around = [
            own(),
            bridge(225.0, 0.0, "West"),
            bridge(275.0, 0.0, "East"),
            bridge(250.0, 15.0, "North"),
            bridge(250.0, -15.0, "South"),
        ];
        assert_eq!(name(&around), None);
    }

    /// Bridges with the same clearance that are apart have it each. The width of 20 pixels is 190 m.
    #[test]
    fn two_bridges_have_two_clearances() {
        let bridge = |y| Span("ONE", "BRIDGE", 100.0, 200.0, y, json!({"VERCLR": 9.0}));
        let charts = [chart("ONE", 0.0, 512.0)];
        let labels = shown(&charts, &[bridge(0.0), bridge(20.0)], tile(0));
        assert_eq!(labels.len(), 2);
    }

    /// Wherever the edges of the tiles are, one tile has each clearance, on the same place and with the same sides.
    #[test]
    fn tiles_agree_on_where_a_clearance_goes() {
        let charts = [chart("ONE", -2000.0, 2000.0)];
        let all = |shift: f64| {
            let line = |x0: f64, x1: f64, y, clearance: f64| {
                let props = json!({"VERCLR": clearance, "HORCLR": 50.0 + clearance});
                Span("ONE", "BRIDGE", x0 + shift, x1 + shift, y, props)
            };
            let spans = [
                line(0.0, 700.0, 0.0, 20.0),
                line(200.0, 420.0, 12.0, 9.0),
                line(440.0, 520.0, 30.0, 30.0),
                line(430.0, 440.0, 0.0, 5.0),
            ];
            let dangers: Vec<(&str, f64, f64)> = (0..60)
                .map(|i| {
                    let class = ["OBSTRN", "SOUNDG", "PILPNT"][i % 3];
                    let x = f64::from(i as u32 * 37 % 60) * 12.0 + shift;
                    (class, x, f64::from(i as u32 * 23 % 9) * 5.0 - 20.0)
                })
                .collect();
            let mut labels = Vec::new();
            for x in -1..=2 {
                labels.extend(found_among(&charts, &spans, &dangers, tile(x)));
            }
            let mut places: Vec<String> = labels
                .into_iter()
                .map(|(x, p)| format!("{:.0} {}", x - shift, json!(p)))
                .collect();
            places.sort();
            places
        };
        let expected = all(0.0);
        for squares in 1..32 {
            let found = all(f64::from(squares) * 16.0);
            let more: Vec<_> = found.iter().filter(|p| !expected.contains(p)).collect();
            let less: Vec<_> = expected.iter().filter(|p| !found.contains(p)).collect();
            assert!(
                more.is_empty() && less.is_empty(),
                "{squares}: {more:?} {less:?}"
            );
        }
    }

    /// A cable on two charts that meet in it, and on a smaller-scale one under both, is one with a label in the
    /// middle, which one of two tiles has.
    #[test]
    fn a_cable_has_one_label_whatever_charts_and_tiles_it_is_on() {
        let cable = |chart, x0, x1| Span(chart, "CBLOHD", x0, x1, 0.0, json!({"VERCLR": 60.9}));
        let charts = [
            chart("EAST", 500.0, 900.0),
            chart("WEST", 0.0, 500.0),
            chart("SMALL", -900.0, 900.0),
        ];
        let spans = [
            cable("EAST", 500.0, 680.0),
            cable("WEST", 400.0, 500.0),
            cable("SMALL", 401.0, 681.0),
        ];
        assert_eq!(shown(&charts, &spans, tile(0)), []);
        let labels = shown(&charts, &spans, tile(1));
        assert_eq!(
            read(&labels),
            [(540.0, json!(60.9), Value::Null, Value::Null)]
        );
        assert_eq!(labels[0].1["NAME"], "EAST");
        assert_eq!(labels[0].1["_CL"], "CBLOHD");
    }

    /// Two log ponds of one chart are two dangers, and one that goes on in the next chart is one.
    #[test]
    fn log_ponds_share_a_symbol_only_across_charts() {
        let pond = |chart, x0, x1| Span(chart, "LOGPON", x0, x1, 0.0, json!({}));
        let charts = [chart("EAST", 200.0, 512.0), chart("WEST", 0.0, 200.0)];
        let two = [pond("EAST", 210.0, 240.0), pond("EAST", 240.0, 270.0)];
        assert_eq!(found(&charts, &two, tile(0)).len(), 2);
        let one = [pond("EAST", 200.0, 240.0), pond("WEST", 160.0, 200.0)];
        let labels = found(&charts, &one, tile(0));
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].1["SY"], "FLTHAZ02");
    }

    /// An object that is found on the way is followed only when it shares a label, also one that does so only with
    /// what is found later.
    #[test]
    fn related_objects_are_followed() {
        let symbology = Symbology {
            layers: LayerFactory::new(SymbologyConfig::default(), ColorLibrary::default()),
            enumerated: HashSet::new(),
        };
        let object = |id: i64, x: f64, clearance: f64| {
            let line = line_string![(x: x * PIXEL, y: 0.0), (x: (x + 10.0) * PIXEL, y: 0.0)];
            let whole = WholeFeature {
                id,
                chart: "ONE".into(),
                feature: ChartFeature {
                    layer: "BRIDGE".into(),
                    props: json!({"VERCLR": clearance}).as_object().unwrap().clone(),
                    geometry: Some(line.into()),
                    associated_layer_names: Vec::new(),
                    below_scale: false,
                },
            };
            Object::new(&symbology, tile(0), whole).unwrap().unwrap()
        };
        let ids = |objects: &[Object]| objects.iter().map(|o| o.id).collect::<Vec<_>>();
        let mut objects = Objects {
            followed: vec![object(0, 0.0, 9.0)],
            ..Default::default()
        };
        assert!(!objects.follow(Z).is_empty());
        objects.others = vec![object(1, 30.0, 9.0), object(2, 10.0, 8.0)];
        assert!(objects.follow(Z).is_empty());
        objects.others.push(object(3, 10.0, 9.0));
        assert!(!objects.follow(Z).is_empty());
        assert_eq!(ids(&objects.followed), [0, 3, 1]);
        assert_eq!(ids(&objects.others), [2]);
    }
}
