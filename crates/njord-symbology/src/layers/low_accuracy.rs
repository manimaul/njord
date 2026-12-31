//! What marks a position as approximate, from the spatial quality `QUAPOS` that ingest puts on a feature.
//!
//! The rules are S-52's `QUAPOS01`, `QUALIN01` and `QUAPNT02` (Presentation Library 4.0, Part I, §13.2.6 to
//! §13.2.8): a question mark beside a point or a hazard area, and boxes in place of a line. MapLibre cannot
//! draw hollow boxes along a line without a symbol for each, so the line gets thick short dashes.

use crate::layers::prelude::*;

/// The values of QUAPOS that S-52 takes for low accuracy: unsurveyed, inadequately surveyed, approximate,
/// position doubtful, unreliable, reported and not confirmed, reported and confirmed, and estimated.
/// The others are surveyed (1), precisely known (10) and calculated (11).
const LOW: std::ops::RangeInclusive<i32> = 2..=9;

/// A filter for the features whose position is approximate (`["in", "QUAPOS", …]`).
pub fn is_low() -> Value {
    membership(filters::IS_IN)
}

/// A filter for every other feature, those of unknown quality included.
pub fn is_not_low() -> Value {
    membership("!in")
}

fn membership(operator: &str) -> Value {
    let mut filter = vec![json!(operator), json!("QUAPOS")];
    filter.extend(LOW.map(|v| json!(v)));
    Value::Array(filter)
}

/// The marks on the features of one class whose position is approximate, over the class's own symbols.
#[derive(Clone, Copy, Debug)]
pub struct LowAccuracy {
    class: &'static str,
    /// The color of the dashes on its lines, if it has any.
    lines: Option<Color>,
    points: bool,
    areas: bool,
}

impl LowAccuracy {
    /// The classes S-52 checks.
    pub fn all() -> [LowAccuracy; 6] {
        let of = |class, lines, points, areas| LowAccuracy {
            class,
            lines,
            points,
            areas,
        };
        [
            of("COALNE", Some(Color::CSTLN), false, false),
            of("LNDARE", Some(Color::CSTLN), true, false),
            of("SLCONS", Some(Color::CSTLN), true, false),
            of("OBSTRN", Some(Color::CHBLK), true, true),
            of("WRECKS", None, true, true),
            of("UWTROC", None, true, false),
        ]
    }

    pub fn key(&self) -> String {
        format!("{}_LOWACC", self.class)
    }
}

impl Layerable for LowAccuracy {
    fn source_layer(&self) -> Option<&str> {
        Some(self.class)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let mut layers = Vec::new();
        if let Some(color) = self.lines {
            layers.push(b.line_layer_with_color(
                color,
                LineColorOpts {
                    width: 4.0,
                    style: LineStyle::CustomDash(1.0, 1.5),
                    filter: Some(json!([
                        filters::ALL,
                        filters::eq_type_line_string(),
                        is_low()
                    ])),
                    ..Default::default()
                },
            ));
        }
        if self.points {
            let geometry = if self.areas {
                filters::eq_type_point_or_polygon()
            } else {
                filters::eq_type_point()
            };
            layers.push(b.point_layer_from_symbol(PointSymbolOpts {
                symbol: Symbol::Sprite(Sprite::LOWACC01),
                anchor: Anchor::Center,
                // Its pivot point, which puts it to the upper left of what it marks.
                icon_offset: Some(Offset::Coord(-23.2, -25.1)),
                filter: Some(json!([filters::ALL, geometry, is_low()])),
                ..Default::default()
            }));
        }
        layers
    }
}
