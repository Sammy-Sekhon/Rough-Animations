//! Sketching and solid modelling: draw a flat shape on the floor, extrude it into a solid,
//! and combine shapes with union / cut / intersect. Everything here edits the JSON document;
//! the engine does the geometry.

use crate::{Studio, doc::*, num};
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Rect,
    Circle,
    Ngon,
    Star,
    Polygon,
}

impl Tool {
    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => "click a part to select it, drag it to move it, drag empty space to orbit",
            Tool::Rect => "drag from one corner to the opposite corner",
            Tool::Circle => "drag from the centre to the edge",
            Tool::Ngon => "drag from the centre to a corner",
            Tool::Star => "drag from the centre to a tip",
            Tool::Polygon => "click the corners; click the first corner, double-click or press Enter to close; Esc cancels",
        }
    }
}

/// A shape being dragged out: which object, and where the drag started on the floor.
pub struct Sketching {
    pub index: usize,
    pub start: (f32, f32),
}

pub const FLAT_KINDS: &[&str] = &["rect", "circle", "ellipse", "ngon", "star", "polygon"];

/// Keys that describe the outline of a flat shape (as opposed to its placement or look).
const SHAPE_KEYS: &[&str] = &["radius", "width", "height", "rx", "ry", "sides", "points", "outer", "inner", "shift"];

pub fn is_flat(o: &Value) -> bool {
    o["kind"].as_str().is_some_and(|k| FLAT_KINDS.contains(&k))
}

fn shape_part(o: &Value) -> Map<String, Value> {
    let mut shape = Map::new();
    shape.insert("kind".into(), o["kind"].clone());
    for k in SHAPE_KEYS {
        if let Some(v) = o.get(*k) {
            shape.insert((*k).into(), v.clone());
        }
    }
    shape
}

/// A flat sketch becomes a prism of the given height standing on the floor where the sketch lay.
pub fn extrude_value(o: &Value, height: f64) -> Option<Value> {
    if !is_flat(o) {
        return None;
    }
    let at = o.get("at").or_else(|| o.get("base_at")).cloned().unwrap_or(json!([0, 0, 0]));
    let mut out = Map::new();
    out.insert("id".into(), o["id"].clone());
    out.insert("kind".into(), json!("prism"));
    out.insert("shape".into(), Value::Object(shape_part(o)));
    out.insert("height".into(), num(height));
    out.insert("base_at".into(), json!([at[0].clone(), 0, at[2].clone()]));
    for (k, v) in o.as_object()? {
        if !(SHAPE_KEYS.contains(&k.as_str()) || matches!(k.as_str(), "id" | "kind" | "at" | "base_at")) {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(Value::Object(out))
}

/// The inverse of [`extrude_value`]: back to the flat sketch, to change its outline.
pub fn flatten_value(o: &Value) -> Option<Value> {
    if o["kind"] != "prism" {
        return None;
    }
    let shape = o["shape"].as_object()?;
    let base = o.get("base_at").or_else(|| o.get("at")).cloned().unwrap_or(json!([0, 0, 0]));
    let mut out = Map::new();
    out.insert("id".into(), o["id"].clone());
    for (k, v) in shape {
        out.insert(k.clone(), v.clone());
    }
    out.insert("at".into(), json!([base[0].clone(), 0, base[2].clone()]));
    for (k, v) in o.as_object()? {
        if !matches!(k.as_str(), "id" | "kind" | "shape" | "height" | "at" | "base_at") {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(Value::Object(out))
}

/// `a` combined with `b` (`op` is `union`, `minus` or `intersect`). The engine combines shapes
/// before they are placed, so `b` goes in with a shift that puts it where it was on the floor.
pub fn boolean_value(a: &Value, b: &Value, op: &str) -> Result<Value, String> {
    if !is_flat(a) || !is_flat(b) {
        return Err("shapes can only be combined while they are flat sketches (not extruded)".into());
    }
    let place = |o: &Value| {
        let at = o.get("at").unwrap_or(&Value::Null);
        (at[0].as_f64().unwrap_or(0.0), at[2].as_f64().unwrap_or(0.0))
    };
    let ((ax, az), (bx, bz)) = (place(a), place(b));
    let mut other = shape_part(b);
    let (sx, sy) = other.get("shift").map_or((0.0, 0.0), |s| (s[0].as_f64().unwrap_or(0.0), s[1].as_f64().unwrap_or(0.0)));
    other.insert("shift".into(), json!([num(bx - ax + sx), num(-(bz - az) + sy)]));
    let mut out = a.clone();
    let m = out.as_object_mut().ok_or("not an object")?;
    match m.get_mut(op) {
        None => {
            m.insert(op.into(), Value::Object(other));
        }
        // A second cut is a union of the cut-outs; other operations can only be applied once.
        Some(existing) if op == "minus" => {
            let mut e = existing.clone();
            let mut tail = e.as_object_mut().ok_or("not an object")?;
            let mut guard = 0;
            while tail.contains_key("union") && guard < 64 {
                tail = tail.get_mut("union").and_then(Value::as_object_mut).ok_or("not an object")?;
                guard += 1;
            }
            tail.insert("union".into(), Value::Object(other));
            *existing = e;
        }
        Some(_) => return Err(format!("this shape already has a {op}; extrude it or start from a fresh sketch")),
    }
    Ok(out)
}

impl Studio {
    /// The floor point `(x, z)` under a window position, snapped to the grid.
    pub fn ground_at(&self, p: Point<Pixels>) -> Option<(f32, f32)> {
        let (x, y) = self.to_fig(p)?;
        let fig = self.fig.as_ref()?;
        let v = fig.stage.pixel(x * fig.ratio, y * fig.ratio);
        let snap = self.snap as f32;
        let q = |a: f32| if snap > 0.0 { (a / snap).round() * snap } else { (a * 10.0).round() / 10.0 };
        Some((q(v.x), q(v.z)))
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.poly.clear();
        self.sketching = None;
        self.pending_bool = None;
        self.status = tool.hint().to_string();
    }

    /// Returns true when the click was used by a sketch tool.
    pub fn sketch_down(&mut self, ev: &MouseDownEvent) -> bool {
        if self.tool == Tool::Select {
            return false;
        }
        let Some(g) = self.ground_at(ev.position) else { return true };
        if self.tool == Tool::Polygon {
            let close = ev.click_count >= 2
                || self.poly.first().is_some_and(|f| {
                    self.poly.len() >= 3 && (f.0 - g.0).abs() + (f.1 - g.1).abs() < 14.0 / self.camera_f("zoom", 1.0) as f32
                });
            if close {
                self.finish_polygon();
            } else if self.poly.last() != Some(&g) {
                self.poly.push(g);
            }
            return true;
        }
        let kind = match self.tool {
            Tool::Rect => "rect",
            Tool::Circle => "circle",
            Tool::Ngon => "ngon",
            _ => "star",
        };
        let id = unique_id(&self.doc, kind);
        let mut o = template(kind, &id);
        o["at"] = json!([num(g.0 as f64), 0, num(g.1 as f64)]);
        let idx = self.mutate(|d| {
            let a = d["objects"].as_array_mut().unwrap();
            a.push(o);
            a.len() - 1
        });
        self.sketching = Some(Sketching { index: idx, start: g });
        self.sel_obj = Some(idx);
        true
    }

    pub fn sketch_move(&mut self, ev: &MouseMoveEvent) {
        let (Some(sk), Some(g)) = (&self.sketching, self.ground_at(ev.position)) else { return };
        let (idx, s) = (sk.index, sk.start);
        let tool = self.tool;
        let (dx, dz) = (f64::from(g.0 - s.0), f64::from(g.1 - s.1));
        let r = (dx * dx + dz * dz).sqrt();
        self.mutate_with(false, |d| {
            let Some(o) = d["objects"].get_mut(idx) else { return };
            match tool {
                Tool::Rect => {
                    o["at"] = json!([num(f64::from(s.0) + dx / 2.0), 0, num(f64::from(s.1) + dz / 2.0)]);
                    o["width"] = num(dx.abs().max(1.0));
                    o["height"] = num(dz.abs().max(1.0));
                }
                Tool::Circle | Tool::Ngon => o["radius"] = num(r.max(1.0)),
                Tool::Star => {
                    o["outer"] = num(r.max(2.0));
                    o["inner"] = num((r * 0.46).max(1.0));
                }
                _ => {}
            }
        });
    }

    pub fn sketch_up(&mut self, _ev: &MouseUpEvent) {
        let Some(sk) = self.sketching.take() else { return };
        let tiny = {
            let o = &self.doc["objects"][sk.index];
            let size = |k: &str| o[k].as_f64().unwrap_or(0.0);
            match o["kind"].as_str() {
                Some("rect") => size("width") < 2.0 || size("height") < 2.0,
                Some("star") => size("outer") < 3.0,
                _ => size("radius") < 2.0,
            }
        };
        if tiny {
            // A click without a drag: drop the empty sketch rather than leave a speck.
            self.undo();
            self.sel_obj = None;
            return;
        }
        let (kind, id) = {
            let o = &self.doc["objects"][sk.index];
            (o["kind"].as_str().unwrap_or("").to_string(), o["id"].as_str().unwrap_or("").to_string())
        };
        self.after_new_object(&id);
        self.status = format!("sketched {kind} {id}: set its colour, or press Extrude in the inspector");
        self.tool = Tool::Select;
    }

    pub fn finish_polygon(&mut self) {
        if self.poly.len() < 3 {
            self.poly.clear();
            return;
        }
        let pts = std::mem::take(&mut self.poly);
        let n = pts.len() as f32;
        let (cx, cz) = (pts.iter().map(|p| p.0).sum::<f32>() / n, pts.iter().map(|p| p.1).sum::<f32>() / n);
        let points: Vec<Value> = pts.iter().map(|p| json!([num(f64::from(p.0 - cx)), num(f64::from(-(p.1 - cz)))])).collect();
        let id = unique_id(&self.doc, "polygon");
        let o = json!({ "id": id, "kind": "polygon", "points": points, "at": [num(f64::from(cx)), 0, num(f64::from(cz))], "fill": "sky" });
        let idx = self.mutate(|d| {
            let a = d["objects"].as_array_mut().unwrap();
            a.push(o);
            a.len() - 1
        });
        self.sel_obj = Some(idx);
        self.after_new_object(&id);
        self.status = format!("sketched polygon {id}");
        self.tool = Tool::Select;
    }

    pub fn sketch_key(&mut self, key: &str) -> bool {
        match (self.tool, key) {
            (Tool::Polygon, "enter") => self.finish_polygon(),
            (t, "escape") if t != Tool::Select => self.set_tool(Tool::Select),
            _ => return false,
        }
        true
    }

    pub fn extrude(&mut self, i: usize, height: f64) {
        let Some(new) = extrude_value(&self.doc["objects"][i], height) else {
            self.status = "only flat sketches can be extruded".into();
            return;
        };
        self.set_value(&crate::Where::Obj(i), &[], new);
        self.status = "extruded: change `height` in the inspector, or drag it around".into();
    }

    pub fn edit_sketch(&mut self, i: usize) {
        if let Some(flat) = flatten_value(&self.doc["objects"][i]) {
            self.set_value(&crate::Where::Obj(i), &[], flat);
        }
    }

    /// Start a boolean with shape `i`: the next shape clicked on the canvas is combined into it.
    pub fn begin_boolean(&mut self, i: usize, op: &'static str) {
        if !is_flat(&self.doc["objects"][i]) {
            self.status = "combine shapes while they are flat sketches (use Edit sketch on a solid)".into();
            return;
        }
        self.pending_bool = Some((i, op));
        self.status = format!("click the sketch to {} into the selected one (Esc cancels)", if op == "minus" { "cut out" } else { op });
    }

    /// Finish a pending boolean with the clicked object `name`. Returns true if one was pending.
    pub fn finish_boolean(&mut self, name: Option<&str>) -> bool {
        let Some((a_idx, op)) = self.pending_bool.take() else { return false };
        let Some(name) = name else {
            self.status = "boolean cancelled".into();
            return true;
        };
        let objs = self.doc["objects"].as_array().cloned().unwrap_or_default();
        let Some(b_idx) = objs.iter().position(|o| o["id"].as_str() == Some(name)) else { return true };
        if b_idx == a_idx {
            self.status = "pick a different sketch".into();
            return true;
        }
        match boolean_value(&objs[a_idx], &objs[b_idx], op) {
            Ok(merged) => {
                let b_id = name.to_string();
                self.mutate(|d| {
                    d["objects"][a_idx] = merged;
                    d["objects"].as_array_mut().unwrap().remove(b_idx);
                });
                self.drop_steps_for(&b_id);
                self.sel_obj = Some(if b_idx < a_idx { a_idx - 1 } else { a_idx });
                self.status = format!("combined {b_id} into the selection");
            }
            Err(e) => self.status = e,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrude_then_flatten_round_trips() {
        let rect = json!({ "id": "r", "kind": "rect", "width": 40, "height": 20, "at": [10, 0, 30], "fill": "teal" });
        let solid = extrude_value(&rect, 50.0).unwrap();
        assert_eq!(solid["kind"], "prism");
        assert_eq!(solid["height"], 50);
        assert_eq!(solid["shape"]["height"], 20);
        assert_eq!(solid["base_at"], json!([10, 0, 30]));
        assert_eq!(solid["fill"], "teal");
        assert_eq!(flatten_value(&solid).unwrap(), rect);
    }

    #[test]
    fn a_cut_is_placed_relative_to_the_shape_it_cuts() {
        let a = json!({ "id": "a", "kind": "rect", "width": 100, "height": 100, "at": [10, 0, 10] });
        let b = json!({ "id": "b", "kind": "circle", "radius": 20, "at": [30, 0, 0] });
        let cut = boolean_value(&a, &b, "minus").unwrap();
        assert_eq!(cut["minus"]["shift"], json!([20, 10]));
        assert_eq!(cut["minus"]["radius"], 20);
    }

    #[test]
    fn a_second_cut_joins_the_first() {
        let a = json!({ "id": "a", "kind": "rect", "width": 100, "height": 100, "at": [0, 0, 0] });
        let b = json!({ "id": "b", "kind": "circle", "radius": 5, "at": [10, 0, 0] });
        let c = json!({ "id": "c", "kind": "circle", "radius": 5, "at": [-10, 0, 0] });
        let cut = boolean_value(&boolean_value(&a, &b, "minus").unwrap(), &c, "minus").unwrap();
        assert!(cut["minus"]["union"].is_object());
    }

    #[test]
    fn solids_are_not_combined() {
        let solid = json!({ "id": "p", "kind": "prism", "shape": { "kind": "rect", "width": 1, "height": 1 }, "height": 5 });
        let flat = json!({ "id": "c", "kind": "circle", "radius": 2 });
        assert!(boolean_value(&solid, &flat, "union").is_err());
    }
}

// ---- panels ------------------------------------------------------------------------------

use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use gpui::{Context, Div, ParentElement as _, Styled as _, div, px};
use gpui_icons::{LucideIcon, lucide};

impl Studio {
    /// Buttons that turn the selected shape into a solid, back into a sketch, or combine it.
    pub fn solid_tools(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let o = &self.doc["objects"][i];
        let mut row = div().flex().flex_wrap().gap_1();
        if is_flat(o) {
            row = row
                .child(
                    Button::new("insp-extrude")
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Default)
                        .child(lucide(LucideIcon::ArrowUp).size(px(12.)))
                        .label("Extrude")
                        .on_click(self.click(cx, move |s| s.extrude(i, 60.0))),
                )
                .child(
                    Button::new("insp-b-union")
                        .size(ButtonSize::Xs)
                        .variant(if self.pending_bool == Some((i, "union")) {
                            ButtonVariant::Default
                        } else {
                            ButtonVariant::Secondary
                        })
                        .child(lucide(LucideIcon::Combine).size(px(12.)))
                        .label("Union…")
                        .on_click(self.click(cx, move |s| s.begin_boolean(i, "union"))),
                )
                .child(
                    Button::new("insp-b-cut")
                        .size(ButtonSize::Xs)
                        .variant(if self.pending_bool == Some((i, "minus")) {
                            ButtonVariant::Default
                        } else {
                            ButtonVariant::Secondary
                        })
                        .child(lucide(LucideIcon::Scissors).size(px(12.)))
                        .label("Cut…")
                        .on_click(self.click(cx, move |s| s.begin_boolean(i, "minus"))),
                )
                .child(
                    Button::new("insp-b-int")
                        .size(ButtonSize::Xs)
                        .variant(if self.pending_bool == Some((i, "intersect")) {
                            ButtonVariant::Default
                        } else {
                            ButtonVariant::Secondary
                        })
                        .label("Intersect…")
                        .on_click(self.click(cx, move |s| s.begin_boolean(i, "intersect"))),
                );
        } else if o["kind"] == "prism" {
            row = row.child(
                Button::new("insp-flatten")
                    .size(ButtonSize::Xs)
                    .variant(ButtonVariant::Secondary)
                    .child(lucide(LucideIcon::PenTool).size(px(12.)))
                    .label("Edit sketch")
                    .on_click(self.click(cx, move |s| s.edit_sketch(i))),
            );
        }
        div().flex().flex_col().child(row).child(div().h(px(2.0)))
    }
}
