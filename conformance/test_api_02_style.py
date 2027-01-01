"""P-API-2: `GET /v1/style/{depth}/{theme}[?c=]` — the full MapLibre style for every combination.

The style must be byte-equal after `{BASE}` normalisation (audit API-2, SY-13). The same bytes are
pinned by the Kotlin unit fixture P-SY-7 (`testdata/symbology/style/<depth>_<theme>.json`), which
is compared against the live style here when present.
"""

import json
from pathlib import Path

import pytest

from lib import mask as masklib
from lib.engine import Spec

G = "api_02_style"
DEPTHS = ("meters", "feet", "fathoms")
THEMES = ("day", "dusk", "night")
CUSTOM = (None, "sweden", "shom")  # crates/njord-server/resources/colors.json `custom` keys
FIXTURE_BASE = "https://njord.test"  # baseUrl the P-SY-7 fixtures are generated with
STYLE_FIXTURES = Path(__file__).resolve().parents[1] / "testdata" / "symbology" / "style"
# D16 (docs/CHART_ACCESS_CONTROL.md): the port draws a restricted chart's coverage outline in
# CHRED, so the PLY layer's `line-color` is a `case` expression where the recorded Kotlin style
# has a plain CURSR. One `body_patch` per golden, keyed by its case name.
PLY_OUTLINE = json.loads((Path(__file__).parent / "port_bodies" / "style_ply_outline.json").read_text())["patches"]


# D17 (docs/TEST_COVERAGE_AUDIT.md): the port draws no name on buoys, light floats, beacons, daymarks
# and control points, so those label layers are removed from the recorded style.
NAME_LABELS = json.loads((Path(__file__).parent / "port_bodies" / "style_name_labels.json").read_text())["patches"]


# D18 (docs/SOUNDING_DECLUTTER.md): the port draws depths as one label each, in layers by depth band.
SOUNDINGS = json.loads((Path(__file__).parent / "port_bodies" / "style_soundings.json").read_text())["patches"]


# D21, D22 and D23 (docs/TEST_COVERAGE_AUDIT.md): the port draws wreck areas and wreck depths, water
# outside the charts as an area without data, and depth contours with the safety contour among them.
HAZARDS_AND_CONTOURS = json.loads(
    (Path(__file__).parent / "port_bodies" / "style_hazards_and_contours.json").read_text()
)["patches"]


# D25 to D39 (docs/TEST_COVERAGE_AUDIT.md): the rest of the port's S-52 symbology (obstructions, lights,
# restrictions, traffic and low accuracy), and the depths it was drawn with as metadata.
S52_HIGH = json.loads((Path(__file__).parent / "port_bodies" / "style_s52_high.json").read_text())["patches"]


def style_port(case):
    # In this order: each pointer is an index into the layers as the steps before it left them.
    return {
        "decision": "D16, D17, D18, D21, D22, D23, D25, D26, D27, D28, D29, D30, D31, D32, D33, D34, D35, D36, "
        "D37, D38, D39",
        "body_patch": PLY_OUTLINE[case] + NAME_LABELS[case] + SOUNDINGS[case] + HAZARDS_AND_CONTOURS[case]
        + S52_HIGH[case],
    }


COMBOS = [(d, t, c) for d in DEPTHS for t in THEMES for c in CUSTOM]


def style_path(depth, theme, custom):
    return f"/v1/style/{depth}/{theme}" + (f"?c={custom}" if custom else "")


def golden_name(depth, theme, custom):
    return f"{G}/{depth}_{theme}" + (f"_{custom}" if custom else "")


@pytest.mark.parametrize("depth,theme,custom", COMBOS, ids=lambda v: str(v))
def test_style_is_exact(checker, depth, theme, custom):
    # kind="style": generated layer ids are normalised (`DEPARE_fill_17` -> `DEPARE_fill#1`) because
    # the Kotlin server renumbers them on every request; see lib/mask.normalize_style.
    name = golden_name(depth, theme, custom)
    checker.check(name, Spec(
        style_path(depth, theme, custom), kind="style", port=style_port(name.removeprefix(f"{G}/")),
        note="D16: the PLY outline's line-color is a case expression on the port; D17: no names on buoys, beacons and control points; D18: depth labels by band; D21: wreck areas and depths; D22: water without a chart; D23: contours; D25 to D39: S-52's other symbols, and metadata",
    ))


def test_unknown_custom_theme_falls_back_to_the_base_theme(checker, client):
    checker.check(f"{G}/meters_day_unknown_custom", Spec(
        "/v1/style/meters/day?c=nope", kind="style", port=style_port("meters_day_unknown_custom"),
        note="D16: the PLY outline's line-color is a case expression on the port; D17: no names on buoys, beacons and control points; D18: depth labels by band; D21: wreck areas and depths; D22: water without a chart; D23: contours; D25 to D39: S-52's other symbols, and metadata",
    ))
    base = masklib.normalize_style(client.get("/v1/style/meters/day").json())
    assert masklib.normalize_style(client.get("/v1/style/meters/day?c=nope").json()) == base


@pytest.mark.port_only
def test_a_date_adds_its_filter_and_nothing_else(client):
    # D30: with `date`, every layer of the chart also asks whether the object is there on that day.
    base = client.get("/v1/style/meters/day").json()
    dated = client.get("/v1/style/meters/day?date=20260704").json()
    assert [l["id"] for l in dated["layers"]] == [l["id"] for l in base["layers"]]
    for plain, layer in zip(base["layers"], dated["layers"]):
        if "source-layer" not in plain:
            assert layer == plain
            continue
        assert "_DS" in json.dumps(layer["filter"])
        assert {**layer, "filter": None} == {**plain, "filter": None}


@pytest.mark.port_only
@pytest.mark.parametrize("date", ["20260230", "2026-07-04", ""])
def test_a_date_that_is_no_day_is_400(client, date):
    assert client.get(f"/v1/style/meters/day?date={date}").status_code == 400


@pytest.mark.parametrize("path", ["/v1/style/bogus/day", "/v1/style/meters/bogus"])
def test_unknown_depth_or_theme(checker, path):
    # Pinned as observed. The handler means to answer 404, but the Kotlin server answers 500 because
    # `call.respond(HttpStatusCode.NotFound, Any())` cannot serialise `Any` (candidate defect; no
    # port decision recorded yet).
    checker.check(f"{G}/unknown_{path.split('/')[3]}_{path.split('/')[4]}", Spec(path, note="Kotlin answers 500 where 404 was intended"))


def _fixture_style(depth, theme, custom):
    """The P-SY-7 fixture body, whichever of the plausible file names and layouts it uses."""
    candidates = [f"{depth}_{theme}.json"] if custom is None else [f"{depth}_{theme}_{custom}.json", f"{depth}_{theme}_c_{custom}.json"]
    for name in candidates:
        path = STYLE_FIXTURES / name
        if path.exists():
            doc = json.loads(path.read_text())
            if isinstance(doc, dict) and "cases" in doc:
                for case in doc["cases"]:
                    if custom is None or custom in json.dumps(case.get("input")):
                        return case["expected"]
                return doc["cases"][0]["expected"]
            if isinstance(doc, dict) and "expected" in doc and "version" not in doc:
                return doc["expected"]
            return doc
    return None


@pytest.mark.parametrize("depth,theme,custom", COMBOS, ids=lambda v: str(v))
def test_style_equals_the_P_SY_7_fixture(client, depth, theme, custom):
    expected = _fixture_style(depth, theme, custom)
    if expected is None:
        pytest.skip(f"no P-SY-7 fixture under {STYLE_FIXTURES} for {depth}/{theme}/{custom}")
    actual = client.get(style_path(depth, theme, custom)).json()
    expected = masklib.normalize_style(masklib.normalize_base(expected, FIXTURE_BASE))
    actual = masklib.normalize_style(masklib.normalize_base(actual, client.base_url))
    diffs = masklib.differences(expected, actual)
    assert not diffs, "\n".join(diffs)
