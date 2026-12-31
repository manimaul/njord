//! Text forms of values the UI shows: depth unit and theme names, durations and ingest status
//! messages.
//!
//! Numbers need nothing here: they print the way JavaScript prints them (`14.0` as `14`), which
//! Rust's `Display` matches for every value the UI shows.

use std::f64::consts::PI;

use njord_model::{Depth, InsertItem, ThemeMode, WsMsg};

/// The upper-case name of a [`Depth`] unit as the nav bar shows it: `FATHOMS`, `METERS`, `FEET`.
pub const fn depth_name(depth: Depth) -> &'static str {
    match depth {
        Depth::Fathoms => "FATHOMS",
        Depth::Meters => "METERS",
        Depth::Feet => "FEET",
    }
}

/// A depth in meters as text in a unit, with at most one decimal: `6 m`, `19.7 ft`, `3.3 fm`.
pub fn depth_in(meters: f32, unit: Depth) -> String {
    let (per_meter, name) = match unit {
        Depth::Meters => (1.0, "m"),
        Depth::Feet => (3.28084, "ft"),
        Depth::Fathoms => (0.546807, "fm"),
    };
    format!(
        "{} {name}",
        (f64::from(meters) * per_meter * 10.0).round() / 10.0
    )
}

/// How many times larger than its compilation scale a chart is shown, `None` when it is not enlarged.
///
/// `compilation_scale` is the denominator (20000 for 1:20,000), and `zoom` and `latitude` say how the map
/// shows it. S-52 wants this told to the mariner (Presentation Library 4.0, Part I, §10.1.10): enlarging a
/// chart adds no detail and hides how coarse its positions are.
pub fn overscale(compilation_scale: i32, zoom: f64, latitude: f64) -> Option<f64> {
    /// Meters around the equator per CSS pixel at zoom 0, where the world is one tile of 512 pixels.
    const EQUATOR_PER_PIXEL: f64 = 2.0 * PI * 6_378_137.0 / 512.0;
    /// The size of a pixel that map scales on a screen are reckoned with, in meters.
    const PIXEL: f64 = 0.000_28;
    let display_scale = EQUATOR_PER_PIXEL * latitude.to_radians().cos() / zoom.exp2() / PIXEL;
    let factor = (f64::from(compilation_scale) / display_scale * 10.0).round() / 10.0;
    (factor > 1.0).then_some(factor)
}

/// The name of a [`ThemeMode`] as the nav bar shows it: `Day`, `Dusk`, `Night`.
pub const fn mode_name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Day => "Day",
        ThemeMode::Dusk => "Dusk",
        ThemeMode::Night => "Night",
    }
}

/// A duration of whole seconds as `6d 23h 59m 58s`.
///
/// Leading and trailing zero units are left out but inner ones are kept (`1h`, `1h 0m 5s`,
/// `1d 1h`); zero is `0s`. A negative duration is prefixed with `-`, in parentheses when it has
/// more than one unit (`-5s`, `-(1h 30m)`).
pub fn duration_to_string(seconds: i64) -> String {
    if seconds == 0 {
        return "0s".to_owned();
    }
    let negative = seconds < 0;
    let total = seconds.unsigned_abs();
    let (days, hours, minutes, secs) = (
        total / 86_400,
        total % 86_400 / 3600,
        total % 3600 / 60,
        total % 60,
    );
    let (has_days, has_hours, has_minutes, has_seconds) =
        (days != 0, hours != 0, minutes != 0, secs != 0);
    let mut parts = Vec::new();
    if has_days {
        parts.push(format!("{days}d"));
    }
    if has_hours || (has_days && (has_minutes || has_seconds)) {
        parts.push(format!("{hours}h"));
    }
    if has_minutes || (has_seconds && (has_hours || has_days)) {
        parts.push(format!("{minutes}m"));
    }
    if has_seconds {
        parts.push(format!("{secs}s"));
    }
    let body = parts.join(" ");
    match (negative, parts.len() > 1) {
        (false, _) => body,
        (true, false) => format!("-{body}"),
        (true, true) => format!("-({body})"),
    }
}

fn insert_item(item: &InsertItem) -> String {
    format!(
        "InsertItem(chartName={}, featureCount={})",
        item.chart_name, item.feature_count
    )
}

/// A [`WsMsg`] as `Name(field=value, …)`, which the chart installer prints for a finished or
/// failed ingest.
///
/// Fields use their camel-case JSON names and lists print as `[a, b]`, e.g.
/// `Error(isFatal=true, message=bad zip)` or
/// `CompletionReport(totalFeatureCount=5163, totalChartCount=1, items=[InsertItem(chartName=US5WA22M, featureCount=5158)], failedCharts=[], ms=812)`.
/// [`WsMsg::Idle`] is plain `Idle`.
pub fn ws_msg_to_string(msg: &WsMsg) -> String {
    match msg {
        WsMsg::Error { is_fatal, message } => {
            format!("Error(isFatal={is_fatal}, message={message})")
        }
        WsMsg::Info {
            feature,
            total_features,
            chart,
            total_charts,
        } => format!(
            "Info(feature={feature}, totalFeatures={total_features}, chart={chart}, totalCharts={total_charts})"
        ),
        WsMsg::CompletionReport {
            total_feature_count,
            total_chart_count,
            items,
            failed_charts,
            ms,
        } => format!(
            "CompletionReport(totalFeatureCount={total_feature_count}, totalChartCount={total_chart_count}, items=[{}], failedCharts=[{}], ms={ms})",
            items.iter().map(insert_item).collect::<Vec<_>>().join(", "),
            failed_charts.join(", "),
        ),
        WsMsg::Extracting { progress } => format!("Extracting(progress={progress})"),
        WsMsg::Idle => "Idle".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        for (s, want) in [
            (0, "0s"),
            (5, "5s"),
            (60, "1m"),
            (3605, "1h 0m 5s"),
            (3600, "1h"),
            (86_400, "1d"),
            (86_401, "1d 0h 0m 1s"),
            (90_000, "1d 1h"),
            (604_798, "6d 23h 59m 58s"),
            (-5, "-5s"),
            (-5400, "-(1h 30m)"),
        ] {
            assert_eq!(duration_to_string(s), want, "{s}");
        }
    }

    #[test]
    fn depths_in_units() {
        assert_eq!(depth_in(6.0, Depth::Meters), "6 m");
        assert_eq!(depth_in(6.0, Depth::Feet), "19.7 ft");
        assert_eq!(depth_in(6.0, Depth::Fathoms), "3.3 fm");
    }

    /// At the equator zoom 14 shows about 1:17,000, and at 60° N twice as large.
    #[test]
    fn overscale_factor() {
        assert_eq!(overscale(34_000, 14.0, 0.0), Some(2.0));
        assert_eq!(overscale(34_000, 14.0, 60.0), Some(4.0));
        assert_eq!(overscale(34_000, 13.0, 0.0), None);
        assert_eq!(overscale(10_000, 14.0, 0.0), None);
    }

    #[test]
    fn ws_messages() {
        let report = WsMsg::CompletionReport {
            total_feature_count: 5163,
            total_chart_count: 1,
            items: vec![InsertItem {
                chart_name: "US5WA22M".into(),
                feature_count: 5158,
            }],
            failed_charts: vec![],
            ms: 812,
        };
        assert_eq!(
            ws_msg_to_string(&report),
            "CompletionReport(totalFeatureCount=5163, totalChartCount=1, items=[InsertItem(chartName=US5WA22M, featureCount=5158)], failedCharts=[], ms=812)"
        );
        let error = WsMsg::Error {
            is_fatal: true,
            message: "bad zip".into(),
        };
        assert_eq!(
            ws_msg_to_string(&error),
            "Error(isFatal=true, message=bad zip)"
        );
    }
}
