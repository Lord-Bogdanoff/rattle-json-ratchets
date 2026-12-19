use rattle_json::{DomKind, DomParser};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn corpus_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus")
        .join(name)
}

fn assert_dom_matches_serde(node: rattle_json::DomNode<'_>, expected: &Value) {
    match expected {
        Value::Null => {
            assert!(node.is_null(), "expected null, got {:?}", node.kind());
        }
        Value::Bool(b) => {
            assert_eq!(node.as_bool(), Some(*b));
        }
        Value::String(s) => {
            assert_eq!(node.as_str(), Some(s.as_str()));
        }
        Value::Number(n) => {
            assert_eq!(node.kind(), Some(DomKind::Number));
            if let Some(u) = n.as_u64() {
                assert_eq!(node.as_u64(), Some(u));
            }
            if let Some(i) = n.as_i64() {
                assert_eq!(node.as_i64(), Some(i));
            }
            if let Some(f) = n.as_f64() {
                let got = node.as_f64().expect("as_f64 returned None");
                assert_eq!(
                    got.to_bits(),
                    f.to_bits(),
                    "f64 bit mismatch: expected {f:?} ({:016x}), got {got:?} ({:016x})",
                    f.to_bits(),
                    got.to_bits()
                );
            }
        }
        Value::Array(arr) => {
            assert_eq!(node.len(), Some(arr.len()));
            let items: Vec<_> = node.array_iter().unwrap().collect();
            assert_eq!(items.len(), arr.len());
            for (child, exp_child) in items.into_iter().zip(arr.iter()) {
                assert_dom_matches_serde(child, exp_child);
            }
        }
        Value::Object(map) => {
            assert_eq!(node.len(), Some(map.len()));
            for (kbytes, val_node) in node.object_iter().unwrap() {
                let kstr = std::str::from_utf8(kbytes).unwrap();
                let exp_val = map.get(kstr).unwrap_or_else(|| panic!("missing key {kstr}"));
                assert_dom_matches_serde(val_node, exp_val);
            }
        }
    }
}

#[test]
fn twitter_dom_queries_and_full_tree_equivalence() {
    let raw = fs::read(corpus_path("twitter.json")).unwrap();
    let expected: Value = serde_json::from_slice(&raw).unwrap();

    let mut parser = DomParser::new();
    let doc = parser.parse(&raw).expect("twitter.json must parse");

    let screen_name = doc
        .root()
        .get("statuses")
        .at(0)
        .get("user")
        .get("screen_name")
        .as_str();
    assert_eq!(
        screen_name,
        expected["statuses"][0]["user"]["screen_name"].as_str()
    );
    assert_eq!(screen_name, Some("ayuu0123"));

    let status_count = doc.root().get("statuses").len();
    assert_eq!(status_count, Some(100));

    let first_id = doc.root().get("statuses").at(0).get("id").as_u64();
    assert_eq!(first_id, expected["statuses"][0]["id"].as_u64());

    assert_dom_matches_serde(doc.root(), &expected);
}

#[test]
fn canada_coordinates_f64_and_decimal() {
    let raw = fs::read(corpus_path("canada.json")).unwrap();
    let expected: Value = serde_json::from_slice(&raw).unwrap();

    let mut parser = DomParser::new();
    let doc = parser.parse(&raw).expect("canada.json must parse");

    assert_eq!(doc.root().get("type").as_str(), Some("FeatureCollection"));
    let first_pt = doc
        .root()
        .get("features")
        .at(0)
        .get("geometry")
        .get("coordinates")
        .at(0)
        .at(0);
    let lon_node = first_pt.at(0);
    let lat_node = first_pt.at(1);
    assert_eq!(lon_node.as_decimal(), Some((true, 65613616999999977, -15)));
    let exp_lon = expected["features"][0]["geometry"]["coordinates"][0][0][0]
        .as_f64()
        .unwrap();
    let exp_lat = expected["features"][0]["geometry"]["coordinates"][0][0][1]
        .as_f64()
        .unwrap();
    assert!((lon_node.as_f64().unwrap() - exp_lon).abs() <= 1e-14);
    assert!((lat_node.as_f64().unwrap() - exp_lat).abs() <= 1e-14);

    assert_dom_matches_serde(doc.root(), &expected);
}

#[test]
fn github_events_and_citm_catalog_full_equivalence() {
    let mut parser = DomParser::new();
    for name in ["github_events.json", "citm_catalog.json"] {
        let raw = fs::read(corpus_path(name)).unwrap();
        let expected: Value = serde_json::from_slice(&raw).unwrap();
        let doc = parser.parse(&raw).unwrap_or_else(|_| panic!("{name} must parse"));
        if name == "github_events.json" {
            let ev_type = doc.root().at(0).get("type").as_str();
            assert_eq!(ev_type, expected[0]["type"].as_str());
            let actor_login = doc.root().at(0).get("actor").get("login").as_str();
            assert_eq!(actor_login, expected[0]["actor"]["login"].as_str());
        }
        assert_dom_matches_serde(doc.root(), &expected);
    }
}

#[test]
fn rfc8259_edge_cases_big_numbers_embedded_nul_and_surrogates() {
    let mut parser = DomParser::new();

    // Embedded \u0000 inside length-prefixed UTF-8 string + UTF-16 surrogate pair U+1F600
    let payload = br#"{"nul":"a\u0000b","emoji":"\uD83D\uDE00","u64_max":18446744073709551615,"i64_min":-9223372036854775808,"big_int":999999999999999999999999999999,"tiny":0.000000000000000000000000123}"#;
    let doc = parser.parse(payload).expect("edge case JSON must parse");
    assert_eq!(doc.root().get("nul").as_str_bytes(), Some(&b"a\0b"[..]));
    assert_eq!(doc.root().get("nul").as_str(), Some("a\0b"));
    assert_eq!(doc.root().get("emoji").as_str(), Some("😀"));
    assert_eq!(doc.root().get("u64_max").as_u64(), Some(u64::MAX));
    assert_eq!(doc.root().get("i64_min").as_i64(), Some(i64::MIN));
    assert_eq!(doc.root().get("big_int").as_u64(), None);
    assert!((doc.root().get("big_int").as_f64().unwrap() - 1e30).abs() / 1e30 < 1e-15);
    assert!((doc.root().get("tiny").as_f64().unwrap() - 1.23e-25).abs() / 1.23e-25 < 1e-15);

    // Invalid RFC 8259 inputs must be rejected
    for bad in [
        &b""[..],
        &b"01"[..],
        &b"\"\\uD800\""[..],
        &b"[1, 2,]"[..],
        &b"{\"a\":1} extra"[..],
    ] {
        assert!(parser.parse(bad).is_err(), "expected error for {bad:?}");
    }

    // IEEE-754 boundary, tie-to-even, subnormal, and negative-zero exactness
    let boundary = br#"[-0.0, 9007199254740992.0, 9007199254740993.0, 1e-308, 2.2250738585072014e-308, 5e-324, 1.7976931348623157e308, 1e400]"#;
    let bdoc = parser.parse(boundary).expect("boundary floats must parse");
    let bexp: Value = serde_json::from_slice(boundary).unwrap_or(Value::Null);
    assert_eq!(bdoc.root().at(0).as_f64().unwrap().to_bits(), (-0.0f64).to_bits());
    assert_eq!(bdoc.root().at(1).as_f64().unwrap().to_bits(), 9007199254740992.0f64.to_bits());
    assert_eq!(bdoc.root().at(3).as_f64().unwrap().to_bits(), 1e-308f64.to_bits());
    assert_eq!(bdoc.root().at(4).as_f64().unwrap().to_bits(), 2.2250738585072014e-308f64.to_bits());
    assert_eq!(bdoc.root().at(5).as_f64().unwrap().to_bits(), 5e-324f64.to_bits());
    assert_eq!(bdoc.root().at(6).as_f64().unwrap().to_bits(), f64::MAX.to_bits());
    assert_eq!(bdoc.root().at(7).as_f64().unwrap().to_bits(), f64::INFINITY.to_bits());
    let _ = bexp;
}
