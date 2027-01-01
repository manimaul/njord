//! Geometry Primitives: Point, Line, Area
//!
//! Object: Tunnel
//!
//! Acronym: TUNNEL
//!
//! Code: 151
//!
//! Attributes: BURDEP, CONDTN, HORACC, HORCLR, NOBJNM, OBJNAM, STATUS, VERACC, VERCLR

use crate::layers::label;
use crate::layers::prelude::*;

/// The prop of the name that is drawn, the national one where there is one.
pub(crate) const NAME: &str = "_name";

const AREA_FILL_COLORS: &[Color] = &[Color::DEPVS];
const LINE_COLORS: &[Color] = &[Color::CHBLK, Color::CHGRD];

#[derive(Clone, Copy, Debug, Default)]
pub struct Tunnel;

impl Layerable for Tunnel {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        if float_value(&feature.props, "BURDEP").is_some() {
            feature.area_color(Color::DEPVS);
            feature.line_color(Color::CHBLK);
        } else {
            feature.line_color(Color::CHGRD);
        }
        let name = string_value(&feature.props, "NOBJNM")
            .or_else(|| string_value(&feature.props, "OBJNAM"));
        if let Some(name) = name {
            feature.props.insert(NAME.into(), name.into());
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let label = Label::Property(NAME.into());
        vec![
            b.area_layer_with_fill_colors(AREA_FILL_COLORS),
            b.line_layer_with_colors(
                LINE_COLORS,
                LineColorsOpts {
                    style: LineStyle::DashLine,
                    width: 1.0,
                    ..Default::default()
                },
            ),
            // Not on points, which have the label below.
            label::unplaced(Layer {
                filter: Some(filters::eq_type_polygon()),
                ..b.area_layer_with_text(
                    &label,
                    AreaTextOpts {
                        text_color: Color::CHBLK,
                        halo_color: Color::CHWHT,
                        ..Default::default()
                    },
                )
            }),
            label::unplaced(b.line_layer_with_label(
                &label,
                LineLabelOpts {
                    label_color: Color::CHBLK,
                    highlight_color: Color::CHWHT,
                },
            )),
            b.point_layer_with_label(
                &label,
                PointLabelOpts {
                    label_color: Color::CHBLK,
                    highlight_color: Color::CHWHT,
                    ..Default::default()
                },
            ),
        ]
    }
}

/// The names of the tunnels that are lines or areas, one for all the parts of each, at the points that the tile
/// encoder places for them ([`label`]).
///
/// Above the names of waters and land ([`area_name`](crate::layers::area_name)): those have other places to go,
/// and one over the tunnel would leave it without its name.
#[derive(Clone, Copy, Debug, Default)]
pub struct TunnelNames;

impl TunnelNames {
    pub const KEY: &str = "TUNNEL_NAMES";
}

impl Layerable for TunnelNames {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let name = b.point_layer_with_label(
            &Label::Property(NAME.into()),
            PointLabelOpts {
                label_color: Color::CHBLK,
                highlight_color: Color::CHWHT,
                ..Default::default()
            },
        );
        vec![label::placed(name, label::Label::Name, Some("TUNNEL"))]
    }
}
