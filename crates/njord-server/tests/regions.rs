//! Region archive naming and the manifest against the fixtures.
//!
//! `testdata/regions/timestamps.json` pins archive stems, names, ordering and pruning, and
//! `testdata/regions/manifest.json` the manifest built over a region directory, with the archive
//! stems read in `America/Los_Angeles` as the fixtures were generated.

use njord_server::config::RegionExportConfig;
use njord_server::regions::Regions;
use njord_testdata::{Failures, cases, first_difference, strip_nulls};

const COVERAGE: &str = "POLYGON ((-123 47, -122 47, -122 48, -123 48, -123 47))";
const NEWEST: &str = "MANIFEST_TEST_2026-02-03T04-05-06.mbtiles";
const OLDER: &str = "MANIFEST_TEST_2026-01-02T03-04-05.mbtiles";
/// The archive contents `RegionExportTest` writes.
const ARCHIVE: &[u8] = b"newest archive bytes";

/// Stems are server-local time without an offset, so they resolve in the configured zone, DST
/// transitions included. `Regions::archives_for_region` takes only the files named exactly
/// `<region>_<stamp>.mbtiles`, so `WA` sees none of `WA_SOUND_*`, `WAX_*` or a file whose stamp
/// does not parse, and pruning, which keeps the two newest, leaves those alone.
#[test]
fn timestamps() {
    let zone = jiff::tz::TimeZone::get("America/Los_Angeles").unwrap();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("njord-server-tests/stamps");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in [
        "WA_2026-01-01T00-00-00.mbtiles",
        "WA_2026-02-01T00-00-00.mbtiles",
        "WA_2026-03-01T00-00-00.mbtiles",
        "WA_SOUND_2026-04-01T00-00-00.mbtiles",
        "WA_not-a-stamp.mbtiles",
        "WAX_2026-05-01T00-00-00.mbtiles",
        "WA_2026-02-01T00-00-00.mbtiles.sha256",
    ] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    let regions = Regions::new(&dir, zone);
    let names = |paths: Vec<std::path::PathBuf>| {
        paths
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut failures = Failures::default();
    let cases = cases("regions/timestamps.json");
    for case in &cases {
        let input = &case["input"];
        let a = input["a"].as_str().unwrap();
        let actual = match input["op"].as_str().unwrap() {
            "parseTimestampStem" => regions
                .parse_stem(a)
                .map(|t| serde_json::Value::String(njord_model::instant::format(t)))
                .unwrap_or(serde_json::Value::Null),
            "parseArchiveTimestamp" => regions
                .archive_timestamp(a, input["b"].as_str().unwrap())
                .map(|t| serde_json::Value::String(njord_model::instant::format(t)))
                .unwrap_or(serde_json::Value::Null),
            "archivesForRegion" => names(regions.archives_for_region(a)).into(),
            "pruneOldArchives" => {
                regions.prune_old_archives(a);
                let mut left: Vec<String> = std::fs::read_dir(&dir)
                    .unwrap()
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect();
                left.sort();
                left.join(",").into()
            }
            other => panic!("{other}"),
        };
        failures.check(
            input.to_string(),
            first_difference(&case["expected"], &actual, "").map_or(Ok(()), Err),
        );
    }
    failures.assert_none(cases.len());
    // behavioural: the stem written now parses back to now
    let stamp = regions.current_timestamp();
    assert_eq!(stamp.len(), 19, "{stamp}");
    let parsed = regions.parse_stem(&stamp).unwrap();
    assert!(
        jiff::Timestamp::now().duration_since(parsed).abs() < jiff::SignedDuration::from_secs(2),
        "{stamp} -> {parsed}"
    );
}

#[test]
fn manifest() {
    let region = RegionExportConfig {
        name: "MANIFEST_TEST".into(),
        description: "manifest fixture".into(),
        coverage: COVERAGE.into(),
        restricted: false,
        product: None,
    };
    let zone = jiff::tz::TimeZone::get("America/Los_Angeles").unwrap();
    let mut failures = Failures::default();
    let cases = cases("regions/manifest.json");
    for case in &cases {
        let scenario = case["input"]["scenario"].as_str().unwrap();
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("njord-server-tests/manifest")
            .join(scenario.replace(' ', "_"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        match scenario {
            "no archives" => {}
            "two archives, newest has a sidecar" => {
                std::fs::write(dir.join(NEWEST), ARCHIVE).unwrap();
                std::fs::write(dir.join(OLDER), "older").unwrap();
                std::fs::write(
                    dir.join(format!("{NEWEST}.sha256")),
                    format!("{}  {NEWEST}\n", "0".repeat(64)),
                )
                .unwrap();
            }
            "archive without sidecar" => std::fs::write(dir.join(NEWEST), ARCHIVE).unwrap(),
            "archive with a corrupt sidecar" => {
                std::fs::write(dir.join(NEWEST), ARCHIVE).unwrap();
                std::fs::write(dir.join(format!("{NEWEST}.sha256")), "not a checksum\n").unwrap();
            }
            other => panic!("unknown scenario {other}"),
        }
        let regions = Regions::new(&dir, zone.clone());
        let mut actual =
            serde_json::to_value(regions.manifest(std::slice::from_ref(&region))).unwrap();
        strip_nulls(&mut actual);
        let actual = actual.as_array().unwrap()[0].clone();
        let result = match first_difference(&case["expected"], &actual, "") {
            None => Ok(()),
            Some(d) => Err(d),
        };
        if failures.check(scenario, result).is_some() && scenario == "archive without sidecar" {
            let sidecar = std::fs::read_to_string(dir.join(format!("{NEWEST}.sha256"))).unwrap();
            let expected = format!(
                "{}  {NEWEST}\n",
                case["expected"]["archiveSha256"].as_str().unwrap()
            );
            if sidecar != expected {
                failures.push(format!("{scenario}: sidecar {sidecar:?}"));
            }
        }
    }
    failures.assert_none(cases.len());
}

fn region(name: &str, restricted: bool) -> RegionExportConfig {
    RegionExportConfig {
        name: name.into(),
        description: String::new(),
        coverage: COVERAGE.into(),
        restricted,
        product: None,
    }
}

fn fresh_dir(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("njord-server-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The manifest says whether a region is licensed from its configuration, and reports the
/// producer codes recorded beside its newest archive.
#[test]
fn manifest_reports_restricted_and_producer_codes() {
    let dir = fresh_dir("manifest_producers");
    let regions = Regions::new(&dir, jiff::tz::TimeZone::UTC);
    let configured = [
        region("OPEN", false),
        region("LICENSED", true),
        region("WORLD", true),
    ];
    let entry = |name: &str| {
        let entries = regions.manifest(&configured);
        entries.into_iter().find(|e| e.name == name).unwrap()
    };
    assert!(!entry("OPEN").restricted);
    assert!(
        entry("LICENSED").restricted,
        "known before the first export"
    );
    assert!(
        !entry("WORLD").restricted,
        "WORLD is the base map alone and always public"
    );
    assert_eq!(entry("LICENSED").producer_codes, None, "no archive yet");

    let older = dir.join("LICENSED_2026-01-01T00-00-00.mbtiles");
    let newer = dir.join("LICENSED_2026-02-01T00-00-00.mbtiles");
    std::fs::write(&older, "older").unwrap();
    std::fs::write(&newer, "newer").unwrap();
    assert_eq!(
        entry("LICENSED").producer_codes,
        None,
        "an archive without the sidecar"
    );
    regions
        .write_producers_sidecar(&older, &[550].into())
        .unwrap();
    regions
        .write_producers_sidecar(&newer, &[9999, 550, 8888].into())
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("LICENSED_2026-02-01T00-00-00.mbtiles.producers"))
            .unwrap(),
        "[550,8888,9999]",
        "a JSON array, ascending"
    );
    assert_eq!(
        entry("LICENSED").producer_codes,
        Some(vec![550, 8888, 9999]),
        "the newest archive's"
    );
    std::fs::write(regions.producers_sidecar(&newer), "not json").unwrap();
    assert_eq!(entry("LICENSED").producer_codes, None);
    let json = serde_json::to_value(entry("OPEN")).unwrap();
    assert_eq!(
        (&json["restricted"], &json["producerCodes"]),
        (&serde_json::json!(false), &serde_json::Value::Null)
    );
}

/// A region's archives are the files named exactly `<region>_<stamp>.mbtiles`: a region whose
/// name begins another's claims none of its archives, in the manifest or when pruning.
#[test]
fn a_region_never_claims_the_archives_of_another() {
    let dir = fresh_dir("region_names");
    let regions = Regions::new(&dir, jiff::tz::TimeZone::UTC);
    let stamps = [
        "2026-01-01T00-00-00",
        "2026-02-01T00-00-00",
        "2026-03-01T00-00-00",
    ];
    for region in ["A", "A_B"] {
        for stamp in stamps {
            let archive = dir.join(format!("{region}_{stamp}.mbtiles"));
            std::fs::write(&archive, region).unwrap();
            regions.write_checksum_sidecar(&archive);
            regions
                .write_producers_sidecar(&archive, &[550].into())
                .unwrap();
        }
    }
    std::fs::write(dir.join("A_notastamp.mbtiles"), "x").unwrap();
    let names = |region: &str| -> Vec<String> {
        regions
            .archives_for_region(region)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(
        names("A"),
        [
            "A_2026-03-01T00-00-00.mbtiles",
            "A_2026-02-01T00-00-00.mbtiles",
            "A_2026-01-01T00-00-00.mbtiles"
        ]
    );
    assert_eq!(names("A_B").len(), 3);
    assert!(names("A_").is_empty() && names("").is_empty());
    let manifest = regions.manifest(&[region("A", false), region("A_B", true)]);
    assert_eq!(
        manifest[0].archive.as_deref(),
        Some("A_2026-03-01T00-00-00.mbtiles")
    );
    assert_eq!(
        manifest[1].archive.as_deref(),
        Some("A_B_2026-03-01T00-00-00.mbtiles")
    );

    regions.prune_old_archives("A");
    let left = files(&dir);
    assert_eq!(
        left.iter().filter(|f| f.starts_with("A_B_")).count(),
        9,
        "pruning A leaves every archive and sidecar of A_B: {left:?}"
    );
    assert!(left.contains(&"A_notastamp.mbtiles".to_owned()));
    assert!(
        !left.iter().any(|f| f.starts_with("A_2026-01-01")),
        "A's oldest archive goes with both its sidecars: {left:?}"
    );
    assert_eq!(left.iter().filter(|f| f.starts_with("A_2026")).count(), 6);
}
