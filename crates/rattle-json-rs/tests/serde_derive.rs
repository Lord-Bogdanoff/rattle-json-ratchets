#![cfg(feature = "serde")]

use rattle_json::DomParser;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

fn corpus_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus")
        .join(name)
}

fn assert_values_bitwise_equal(got: &Value, exp: &Value, path: &str) {
    match (got, exp) {
        (Value::Null, Value::Null) => {}
        (Value::Bool(a), Value::Bool(b)) => assert_eq!(a, b, "bool mismatch at {path}"),
        (Value::String(a), Value::String(b)) => assert_eq!(a, b, "string mismatch at {path}"),
        (Value::Number(a), Value::Number(b)) => {
            assert_eq!(a.as_u64(), b.as_u64(), "u64 mismatch at {path}: {a} vs {b}");
            assert_eq!(a.as_i64(), b.as_i64(), "i64 mismatch at {path}: {a} vs {b}");
            match (a.as_f64(), b.as_f64()) {
                (Some(fa), Some(fb)) => assert_eq!(
                    fa.to_bits(),
                    fb.to_bits(),
                    "f64 bits mismatch at {path}: {fa:?} vs {fb:?}"
                ),
                (x, y) => assert_eq!(x, y, "f64 option mismatch at {path}"),
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "array len mismatch at {path}");
            for (i, (va, vb)) in a.iter().zip(b.iter()).enumerate() {
                assert_values_bitwise_equal(va, vb, &format!("{path}[{i}]"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            assert_eq!(a.len(), b.len(), "object len mismatch at {path}");
            for (k, vb) in b {
                let va = a
                    .get(k)
                    .unwrap_or_else(|| panic!("missing key {k:?} at {path}"));
                assert_values_bitwise_equal(va, vb, &format!("{path}.{k}"));
            }
        }
        _ => panic!("kind mismatch at {path}: got {got:?}, expected {exp:?}"),
    }
}

#[test]
fn serde_json_value_parity_across_all_four_corpus_files() {
    for name in [
        "twitter.json",
        "citm_catalog.json",
        "canada.json",
        "github_events.json",
    ] {
        let raw = fs::read(corpus_path(name)).unwrap();
        let expected: Value = serde_json::from_slice(&raw).unwrap();
        let got: Value = rattle_json::from_slice(&raw)
            .unwrap_or_else(|e| panic!("rattle_json::from_slice failed on {name}: {e}"));
        assert_values_bitwise_equal(&got, &expected, name);
        assert_eq!(got, expected, "Value PartialEq mismatch on {name}");
    }
}

#[test]
fn serde_json_value_parity_across_stage2_workloads_and_stress() {
    for name in [
        "mesh.json",
        "apache_builds.json",
        "gsoc-2018.json",
        "instruments.json",
    ] {
        let raw = fs::read(corpus_path(name)).unwrap();
        let expected: Value = serde_json::from_slice(&raw).unwrap();
        let got: Value = rattle_json::from_slice(&raw)
            .unwrap_or_else(|e| panic!("rattle_json::from_slice failed on {name}: {e}"));
        assert_values_bitwise_equal(&got, &expected, name);
    }

    let stress_raw = fs::read(corpus_path("adversarial_stress.json")).unwrap();
    let exp_stress: Value = serde_json::from_slice(&stress_raw).unwrap();
    let got_stress: Value = rattle_json::from_slice(&stress_raw)
        .expect("rattle_json::from_slice must parse adversarial_stress.json");
    assert_eq!(
        got_stress["stress_suite_v1"]["escaped_unicode_strings"],
        exp_stress["stress_suite_v1"]["escaped_unicode_strings"]
    );
    assert_eq!(
        got_stress["stress_suite_v1"]["deep_nesting_spine"],
        exp_stress["stress_suite_v1"]["deep_nesting_spine"]
    );
}

#[derive(Debug, Deserialize, PartialEq)]
struct TwitterFeed {
    statuses: Vec<Tweet>,
    search_metadata: SearchMetadata,
}

#[derive(Debug, Deserialize, PartialEq)]
struct SearchMetadata {
    completed_in: f64,
    max_id: u64,
    max_id_str: String,
    next_results: Option<String>,
    query: String,
    refresh_url: Option<String>,
    count: u32,
    since_id: u64,
    since_id_str: String,
}

#[derive(Debug, Deserialize, PartialEq)]
struct Tweet {
    created_at: String,
    id: u64,
    id_str: String,
    text: String,
    source: String,
    truncated: bool,
    in_reply_to_status_id: Option<u64>,
    in_reply_to_user_id: Option<u64>,
    in_reply_to_screen_name: Option<String>,
    user: TwitterUser,
    retweet_count: u32,
    favorite_count: u32,
    favorited: bool,
    retweeted: bool,
    lang: String,
}

#[derive(Debug, Deserialize, PartialEq)]
struct TwitterUser {
    id: u64,
    id_str: String,
    name: String,
    screen_name: String,
    location: String,
    description: String,
    url: Option<String>,
    protected: bool,
    followers_count: u32,
    friends_count: u32,
    listed_count: u32,
    favourites_count: u32,
    utc_offset: Option<i64>,
}

#[test]
fn typed_twitter_feed_matches_serde_json_and_skips_unknown_fields() {
    let raw = fs::read(corpus_path("twitter.json")).unwrap();
    let expected: TwitterFeed = serde_json::from_slice(&raw).unwrap();
    let got: TwitterFeed = rattle_json::from_slice(&raw).unwrap();
    assert_eq!(got.statuses.len(), 100);
    assert_eq!(got, expected);

    // Repeat via thread-local warm arena to verify deterministic reuse across iterations.
    for _ in 0..5 {
        let again: TwitterFeed = rattle_json::from_slice(&raw).unwrap();
        assert_eq!(again, expected);
    }
}

#[derive(Debug, Deserialize, PartialEq)]
struct GithubEvent {
    id: String,
    #[serde(rename = "type")]
    event_type: String,
    actor: GithubActor,
    repo: GithubRepo,
    public: bool,
    created_at: String,
}

#[derive(Debug, Deserialize, PartialEq)]
struct GithubActor {
    id: u64,
    login: String,
    gravatar_id: String,
    url: String,
    avatar_url: String,
}

#[derive(Debug, Deserialize, PartialEq)]
struct GithubRepo {
    id: u64,
    name: String,
    url: String,
}

#[test]
fn typed_github_events_matches_serde_json() {
    let raw = fs::read(corpus_path("github_events.json")).unwrap();
    let expected: Vec<GithubEvent> = serde_json::from_slice(&raw).unwrap();
    let got: Vec<GithubEvent> = rattle_json::from_slice(&raw).unwrap();
    assert_eq!(got.len(), 30);
    assert_eq!(got, expected);
}

#[derive(Debug, Deserialize, PartialEq)]
struct GeoJsonFeatureCollection {
    #[serde(rename = "type")]
    collection_type: String,
    features: Vec<GeoJsonFeature>,
}

#[derive(Debug, Deserialize, PartialEq)]
struct GeoJsonFeature {
    #[serde(rename = "type")]
    feature_type: String,
    properties: HashMap<String, String>,
    geometry: GeoJsonGeometry,
}

#[derive(Debug, Deserialize, PartialEq)]
struct GeoJsonGeometry {
    #[serde(rename = "type")]
    geometry_type: String,
    coordinates: Vec<Vec<[f64; 2]>>,
}

#[test]
fn typed_canada_geojson_matches_serde_json_bitwise() {
    let raw = fs::read(corpus_path("canada.json")).unwrap();
    let expected: GeoJsonFeatureCollection = serde_json::from_slice(&raw).unwrap();
    let got: GeoJsonFeatureCollection = rattle_json::from_slice(&raw).unwrap();

    assert_eq!(got.collection_type, "FeatureCollection");
    assert_eq!(got.features.len(), 1);
    assert_eq!(got.features[0].properties.get("name").map(String::as_str), Some("Canada"));
    assert_eq!(
        got.features[0].geometry.coordinates.len(),
        expected.features[0].geometry.coordinates.len()
    );

    for (ring_idx, (gring, ering)) in got.features[0]
        .geometry
        .coordinates
        .iter()
        .zip(expected.features[0].geometry.coordinates.iter())
        .enumerate()
    {
        assert_eq!(gring.len(), ering.len(), "ring {ring_idx} length mismatch");
        for (pt_idx, (gpt, ept)) in gring.iter().zip(ering.iter()).enumerate() {
            assert_eq!(
                gpt[0].to_bits(),
                ept[0].to_bits(),
                "lon bits mismatch at ring {ring_idx} pt {pt_idx}"
            );
            assert_eq!(
                gpt[1].to_bits(),
                ept[1].to_bits(),
                "lat bits mismatch at ring {ring_idx} pt {pt_idx}"
            );
        }
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct CitmCatalogTyped {
    area_names: HashMap<u64, String>,
    audience_sub_category_names: HashMap<String, String>,
    seat_category_names: HashMap<u64, String>,
    venue_names: HashMap<String, String>,
}

#[test]
fn typed_citm_catalog_hashmap_string_and_u64_keys() {
    let raw = fs::read(corpus_path("citm_catalog.json")).unwrap();
    let expected: CitmCatalogTyped = serde_json::from_slice(&raw).unwrap();
    let got: CitmCatalogTyped = rattle_json::from_slice(&raw).unwrap();
    assert!(!got.area_names.is_empty());
    assert_eq!(got, expected);
}

#[derive(Debug, Deserialize, PartialEq)]
struct BorrowedMsg<'a> {
    msg: &'a str,
    escaped_slashes: &'a str,
    #[serde(borrow)]
    raw_bytes: &'a [u8],
    opt_note: Option<&'a str>,
}

#[derive(Debug, Deserialize, PartialEq)]
struct BorrowedTwitterFeed<'a> {
    #[serde(borrow)]
    statuses: Vec<BorrowedTweet<'a>>,
}

#[derive(Debug, Deserialize, PartialEq)]
struct BorrowedTweet<'a> {
    id: u64,
    created_at: &'a str,
    text: &'a str,
    source: &'a str,
    #[serde(borrow)]
    user: BorrowedUser<'a>,
}

#[derive(Debug, Deserialize, PartialEq)]
struct BorrowedUser<'a> {
    id: u64,
    name: &'a str,
    screen_name: &'a str,
}

#[test]
fn zero_copy_borrowed_str_and_bytes_even_on_escaped_json_strings() {
    // In serde_json, borrowing `&'a str` on strings with `\n`, `\"`, or `\uXXXX` FAILS at runtime
    // because the unescaped characters don't exist contiguously in the input slice!
    // In Rattle's DOM Tape, ALL strings are already unescaped into `doc.strings`, so `&'a str`
    // and `&'a [u8]` borrow 100% zero-copy on EVERY JSON string!
    let input = br#"{
        "msg": "hello\n\"world\" \uD83D\uDE00",
        "escaped_slashes": "a\/b\\c\td",
        "raw_bytes": "bin\u0000tail",
        "opt_note": "line1\r\nline2",
        "ignored_subtree": {"nested": [1, 2, {"deep": true}]}
    }"#;

    assert!(
        serde_json::from_slice::<BorrowedMsg<'_>>(input).is_err(),
        "sanity check: serde_json cannot borrow escaped strings as &'a str"
    );

    let mut parser = DomParser::new();
    let doc = parser.parse(input).unwrap();
    let borrowed: BorrowedMsg<'_> = doc.deserialize().unwrap();

    assert_eq!(borrowed.msg, "hello\n\"world\" 😀");
    assert_eq!(borrowed.escaped_slashes, "a/b\\c\td");
    assert_eq!(borrowed.raw_bytes, b"bin\0tail");
    assert_eq!(borrowed.opt_note, Some("line1\r\nline2"));

    // Prove pointer provenance: `borrowed.msg` points directly inside `doc.strings`!
    let buf_start = doc.strings.as_ptr() as usize;
    let buf_end = buf_start + doc.strings.len();
    let msg_addr = borrowed.msg.as_ptr() as usize;
    assert!(
        msg_addr >= buf_start && msg_addr + borrowed.msg.len() <= buf_end,
        "borrowed.msg must point directly into doc.strings zero-copy arena"
    );

    // Also test DomNode::deserialize and direct Deserializer trait impl on DomNode<'de>:
    let via_node: BorrowedMsg<'_> = doc.root().deserialize().unwrap();
    assert_eq!(via_node, borrowed);
    let via_trait = BorrowedMsg::deserialize(doc.root()).unwrap();
    assert_eq!(via_trait, borrowed);

    // Test zero-copy borrowing across all 100 tweets of twitter.json (which contain \n, \", \/, \uXXXX)!
    let tw_raw = fs::read(corpus_path("twitter.json")).unwrap();
    let tw_owned: TwitterFeed = serde_json::from_slice(&tw_raw).unwrap();
    let tw_doc = parser.parse(&tw_raw).unwrap();
    let tw_borrowed: BorrowedTwitterFeed<'_> = tw_doc.deserialize().unwrap();
    assert_eq!(tw_borrowed.statuses.len(), 100);
    for (b, o) in tw_borrowed.statuses.iter().zip(tw_owned.statuses.iter()) {
        assert_eq!(b.id, o.id);
        assert_eq!(b.text, o.text);
        assert_eq!(b.source, o.source);
        assert_eq!(b.user.screen_name, o.user.screen_name);
        assert_eq!(b.user.name, o.user.name);
    }
}

#[derive(Debug, Deserialize, PartialEq)]
enum Action<'a> {
    Ping,
    EmptyUnit,
    Count(u64),
    Coords(f64, f64),
    Login {
        #[serde(borrow)]
        user: &'a str,
        admin: bool,
    },
}

#[derive(Debug, Deserialize, PartialEq)]
struct UnitMarker;

#[derive(Debug, Deserialize, PartialEq)]
struct UserId(u64);

#[derive(Debug, Deserialize, PartialEq)]
struct PairStruct(i32, String);

#[derive(Debug, Deserialize, PartialEq)]
struct AllPrimitives {
    b_true: bool,
    b_false: bool,
    i8_v: i8,
    i16_v: i16,
    i32_v: i32,
    i64_min: i64,
    i128_neg_huge: i128,
    u8_v: u8,
    u16_v: u16,
    u32_v: u32,
    u64_max: u64,
    u128_v: u128,
    f32_v: f32,
    f64_neg_zero: f64,
    ch_ascii: char,
    ch_emoji: char,
    unit_v: (),
    unit_struct: UnitMarker,
    newtype_v: UserId,
    tuple_v: (u8, bool, String),
    tuple_struct: PairStruct,
    byte_vec: Vec<u8>,
}

#[test]
fn enums_primitives_tuples_ignored_subtrees_and_errors() {
    // Externally-tagged enums (unit string, {"Unit": null}, newtype, tuple, borrowed struct variant)
    let enum_json = br#"[
        "Ping",
        {"EmptyUnit": null},
        {"Count": 99},
        {"Coords": [-65.5, 44.25]},
        {"Login": {"user": "edgars\n\"admin\"", "admin": true, "extra_ignored": [1, 2, 3]}}
    ]"#;
    let mut parser = DomParser::new();
    let doc = parser.parse(enum_json).unwrap();
    let actions: Vec<Action<'_>> = doc.deserialize().unwrap();
    assert_eq!(
        actions,
        vec![
            Action::Ping,
            Action::EmptyUnit,
            Action::Count(99),
            Action::Coords(-65.5, 44.25),
            Action::Login {
                user: "edgars\n\"admin\"",
                admin: true,
            },
        ]
    );

    // All primitive integer/float/char/unit/newtype/tuple types via `from_str`
    let prim_json = r#"{
        "b_true": true,
        "b_false": false,
        "i8_v": -128,
        "i16_v": -32768,
        "i32_v": -2147483648,
        "i64_min": -9223372036854775808,
        "i128_neg_huge": -15000000000000000000,
        "u8_v": 255,
        "u16_v": 65535,
        "u32_v": 4294967295,
        "u64_max": 18446744073709551615,
        "u128_v": 18446744073709551615,
        "f32_v": 1.5,
        "f64_neg_zero": -0.0,
        "ch_ascii": "Z",
        "ch_emoji": "\uD83D\uDE00",
        "unit_v": null,
        "unit_struct": null,
        "newtype_v": 777,
        "tuple_v": [7, true, "ok"],
        "tuple_struct": [-9, "pair"],
        "byte_vec": [10, 20, 30],
        "unknown_deep": {"a": [{"b": [1, true, null, "skip"]}]}
    }"#;
    let got_prim: AllPrimitives = rattle_json::from_str(prim_json).unwrap();
    assert_eq!(got_prim.i8_v, i8::MIN);
    assert_eq!(got_prim.i16_v, i16::MIN);
    assert_eq!(got_prim.i32_v, i32::MIN);
    assert_eq!(got_prim.i64_min, i64::MIN);
    assert_eq!(got_prim.i128_neg_huge, -15_000_000_000_000_000_000i128);
    assert_eq!(got_prim.u8_v, u8::MAX);
    assert_eq!(got_prim.u64_max, u64::MAX);
    assert_eq!(got_prim.u128_v, u64::MAX as u128);
    assert_eq!(got_prim.f64_neg_zero.to_bits(), (-0.0f64).to_bits());
    assert_eq!(got_prim.ch_ascii, 'Z');
    assert_eq!(got_prim.ch_emoji, '😀');
    assert_eq!(got_prim.newtype_v, UserId(777));
    assert_eq!(got_prim.tuple_struct, PairStruct(-9, "pair".to_string()));
    assert_eq!(got_prim.byte_vec, vec![10, 20, 30]);

    // Error handling checks
    assert!(rattle_json::from_str::<u8>("256").is_err());
    assert!(rattle_json::from_str::<u64>("-1").is_err());
    assert!(rattle_json::from_str::<i8>("-129").is_err());
    assert!(rattle_json::from_str::<i64>("3.14").is_err());
    assert!(rattle_json::from_str::<f64>("1e400").is_err());
    assert!(rattle_json::from_str::<f32>("1e100").is_err());
    assert!(rattle_json::from_str::<char>("\"ab\"").is_err());
    assert!(rattle_json::from_str::<Value>("{bad}").is_err());
    assert!(
        doc.root()
            .get("nonexistent_missing_node")
            .deserialize::<u64>()
            .is_err()
    );
    let multi_key_enum = parser.parse(br#"{"Count": 1, "Ping": null}"#).unwrap();
    assert!(multi_key_enum.deserialize::<Action<'_>>().is_err());
}

#[test]
fn reentrant_from_slice_inside_custom_deserialize_does_not_panic() {
    #[derive(Debug, PartialEq)]
    struct NestedJsonPayload {
        inner: Vec<u64>,
    }

    impl<'de> Deserialize<'de> for NestedJsonPayload {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let embedded_json: &str = Deserialize::deserialize(deserializer)?;
            let inner: Vec<u64> =
                rattle_json::from_str(embedded_json).map_err(serde::de::Error::custom)?;
            Ok(Self { inner })
        }
    }

    let outer = r#""[10, 20, 30]""#;
    let parsed: NestedJsonPayload = rattle_json::from_str(outer).unwrap();
    assert_eq!(
        parsed,
        NestedJsonPayload {
            inner: vec![10, 20, 30]
        }
    );
}
