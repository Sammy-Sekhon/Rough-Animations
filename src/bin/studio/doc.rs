//! The document the studio edits: the same JSON a browser figure uses (see `src/spec.rs`),
//! kept as a plain `serde_json::Value` so saving never loses or reorders anything.

use serde_json::{Value, json};

/// Operations offered in the "add step" row.
pub const OPS: &[&str] = &[
    "create", "write", "fade_in", "uncreate", "fade_out", "move_by", "move_to", "rotate_by",
    "scale_to", "opacity_to", "fill_to", "stroke_to", "wait",
];

pub const EASES: &[&str] =
    &["linear", "quadin", "quadout", "smooth", "cubicout", "sineinout", "backout", "bounceout"];

pub const THEMES: &[&str] = &["light", "dark", "chalkboard", "blueprint", "sepia", "terminal"];

pub const PLANES: &[&str] = &["front", "side", "ground"];

/// Palette names with an approximate swatch, for the colour pickers.
pub const COLORS: &[(&str, u32)] = &[
    ("purple", 0xa882ff),
    ("indigo", 0x6366f1),
    ("sky", 0x7dd3fc),
    ("blue", 0x3b82f6),
    ("teal", 0x14b8a6),
    ("mint", 0x6ee7b7),
    ("green", 0x22c55e),
    ("yellow", 0xfde047),
    ("gold", 0xfacc15),
    ("amber", 0xfbbf24),
    ("orange", 0xfb923c),
    ("red", 0xef4444),
    ("rose", 0xfb7185),
    ("pink", 0xf472b6),
    ("brown", 0x92400e),
    ("stone", 0xa8a29e),
    ("gray", 0x9ca3af),
    ("slate", 0x64748b),
    ("ink", 0x1e1e2e),
    ("black", 0x000000),
    ("white", 0xffffff),
];

/// Properties the inspector offers to add to an object, with their starting value.
pub fn addable_object(kind: &str) -> Vec<(&'static str, Value)> {
    let mut v = vec![
        ("fill", json!("purple")),
        ("stroke", json!("ink")),
        ("opacity", json!(1)),
        ("stroke_width", json!(2)),
        ("rotated", json!([0, 0, 0])),
        ("layer", json!(0)),
        ("hidden", json!(true)),
        ("action", json!("click")),
    ];
    match kind {
        "circle" | "ellipse" | "rect" | "ngon" | "star" | "polygon" | "text" | "label" | "title" => {
            v.push(("plane", json!("front")));
            v.push(("shift", json!([0, 0])));
        }
        _ => {}
    }
    if matches!(kind, "text" | "label" | "title") {
        v.push(("font_size", json!(48)));
        v.push(("handwritten", json!(true)));
        v.push(("animate", json!(true)));
    } else {
        v.push(("solid", json!(true)));
        v.push(("hatched", json!(true)));
    }
    v
}

pub fn addable_step() -> Vec<(&'static str, Value)> {
    vec![("duration", json!(1)), ("delay", json!(0)), ("ease", json!("smooth"))]
}

pub fn addable_root() -> Vec<(&'static str, Value)> {
    vec![
        ("theme", json!("light")),
        ("look", json!("sketch")),
        ("zoom", json!(1)),
        ("yaw", json!(0)),
        ("fps", json!(30)),
        ("wobble", json!(8)),
        ("roughness", json!(1)),
        ("background", json!("#ffffff")),
    ]
}

pub fn default_doc() -> Value {
    json!({
        "width": 900, "height": 600,
        "objects": [
            { "id": "tower", "kind": "cuboid", "size": [80, 110, 80], "base_at": [0, 0, 0], "fill": "purple" },
            { "id": "note", "kind": "text", "text": "hello", "at": [0, 150, 0] }
        ],
        "timeline": [
            { "op": "create", "target": "tower" },
            { "op": "write", "target": "note" },
            { "op": "move_by", "target": "tower", "by": [100, 0, 0], "duration": 1.5 }
        ]
    })
}

pub fn template(kind: &str, id: &str) -> Value {
    let mut o = match kind {
        "cuboid" => json!({ "size": [80, 80, 80], "base_at": [0, 0, 0], "fill": "sky" }),
        "cube" => json!({ "size": 80, "base_at": [0, 0, 0], "fill": "mint" }),
        "cylinder" => json!({ "radius": 40, "height": 80, "base_at": [0, 0, 0], "fill": "amber" }),
        "cone" => json!({ "radius": 40, "height": 90, "base_at": [0, 0, 0], "fill": "rose" }),
        "sphere" => json!({ "radius": 45, "base_at": [0, 0, 0], "fill": "purple" }),
        "circle" => json!({ "radius": 50, "at": [0, 0, 0], "fill": "gold" }),
        "rect" => json!({ "width": 120, "height": 70, "at": [0, 0, 0], "fill": "teal" }),
        "star" => json!({ "points": 5, "outer": 60, "inner": 28, "at": [0, 0, 0], "fill": "gold" }),
        "ngon" => json!({ "sides": 6, "radius": 50, "at": [0, 0, 0], "fill": "mint" }),
        "text" => json!({ "text": "text", "at": [0, 120, 0] }),
        _ => json!({}),
    };
    let m = o.as_object_mut().unwrap();
    let mut out = serde_json::Map::new();
    out.insert("id".into(), json!(id));
    out.insert("kind".into(), json!(kind));
    out.append(m);
    Value::Object(out)
}

/// A fresh step for `op` on `target`.
pub fn step_template(op: &str, target: &str) -> Value {
    match op {
        "wait" => json!({ "op": "wait", "seconds": 0.5 }),
        "move_by" => json!({ "op": op, "target": target, "by": [60, 0, 0] }),
        "move_to" => json!({ "op": op, "target": target, "to": [0, 0, 0] }),
        "rotate_by" => json!({ "op": op, "target": target, "by": [0, 90, 0] }),
        "scale_to" => json!({ "op": op, "target": target, "to": 1.5 }),
        "opacity_to" => json!({ "op": op, "target": target, "to": 0.5 }),
        "fill_to" | "stroke_to" => json!({ "op": op, "target": target, "to": "rose" }),
        _ => json!({ "op": op, "target": target }),
    }
}

/// An id like `box2` that no object uses yet.
pub fn unique_id(doc: &Value, base: &str) -> String {
    let taken: Vec<&str> = doc["objects"]
        .as_array()
        .map(|a| a.iter().filter_map(|o| o["id"].as_str()).collect())
        .unwrap_or_default();
    (1..)
        .map(|n| format!("{base}{n}"))
        .find(|c| !taken.contains(&c.as_str()))
        .unwrap()
}

pub fn object_ids(doc: &Value) -> Vec<String> {
    doc["objects"]
        .as_array()
        .map(|a| a.iter().filter_map(|o| o["id"].as_str().map(String::from)).collect())
        .unwrap_or_default()
}

/// A JSON number that prints as `5` rather than `5.0` when it is whole.
pub fn num(v: f64) -> Value {
    let v = (v * 1000.0).round() / 1000.0;
    if v.fract() == 0.0 && v.abs() < 1e9 { json!(v as i64) } else { json!(v) }
}

/// How much one click on a stepper changes a value.
pub fn step_size(key: &str, op: &str) -> f64 {
    match key {
        "opacity" => 0.1,
        "to" if op == "opacity_to" => 0.1,
        "to" if op == "scale_to" => 0.25,
        "duration" | "delay" | "seconds" => 0.25,
        "sides" | "points" | "layer" | "fps" | "wobble" => 1.0,
        "stroke_width" | "roughness" | "zoom" => 0.5,
        "tracking" => 0.02,
        "font_size" => 4.0,
        "rotated" | "yaw" => 15.0,
        "by" if op == "rotate_by" => 15.0,
        "to" if op == "rotate_to" => 15.0,
        "at" | "base_at" | "by" | "to" | "from" | "shift" => 10.0,
        "width" | "height" => 10.0,
        _ => 5.0,
    }
}

/// Keys whose numbers may go negative.
pub fn signed(key: &str) -> bool {
    matches!(
        key,
        "at" | "base_at" | "by" | "to" | "from" | "shift" | "rotated" | "yaw" | "layer"
    )
}

pub fn color_hex(name: &str) -> Option<u32> {
    if let Some(h) = name.strip_prefix('#') {
        return u32::from_str_radix(h.get(..6)?, 16).ok();
    }
    COLORS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}
