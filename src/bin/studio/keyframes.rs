//! Keyframes. They live in the document under `studio.keys` as a flat list:
//!
//! ```json
//! { "id": "tower", "prop": "pos",     "t": 1.5, "v": [100, 0, 0] }
//! { "id": "tower", "prop": "opacity", "t": 3.0, "v": 0.2 }
//! { "id": "tower", "prop": "event",   "t": 0.0, "op": "create", "d": 1.0 }
//! ```
//!
//! and are compiled into the ordinary timeline steps the engine plays, so a saved file is still
//! a plain figure that the browser components can run. Between keys a property moves smoothly;
//! before its first key it starts from the value written on the object, so one key at 2 s means
//! "get there by 2 s".

use crate::*;

pub const PROPS: &[(&str, &str)] =
    &[("pos", "Position"), ("rot", "Rotation"), ("scale", "Scale"), ("opacity", "Opacity"), ("fill", "Colour")];

pub const EVENTS: &[(&str, &str)] =
    &[("create", "Draw in"), ("write", "Write"), ("fade_in", "Fade in"), ("uncreate", "Draw out"), ("fade_out", "Fade out")];

const EPS: f64 = 0.02;

pub fn keys(doc: &Value) -> &[Value] {
    doc["studio"]["keys"].as_array().map_or(&[], Vec::as_slice)
}

fn obj<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["objects"].as_array()?.iter().find(|o| o["id"].as_str() == Some(id))
}

fn vec3(v: &Value) -> [f64; 3] {
    [v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0), v[2].as_f64().unwrap_or(0.0)]
}

/// The value written on the object itself (what it is before any key).
pub fn base_value(o: &Value, prop: &str) -> Value {
    match prop {
        "pos" => o.get("at").or_else(|| o.get("base_at")).cloned().unwrap_or(json!([0, 0, 0])),
        "rot" => o.get("rotated").cloned().unwrap_or(json!([0, 0, 0])),
        "scale" => o.get("scaled").filter(|v| v.is_number()).cloned().unwrap_or(json!(1)),
        "opacity" => o.get("opacity").cloned().unwrap_or(json!(1)),
        _ => o.get("fill").or_else(|| o.get("color")).cloned().unwrap_or(json!("white")),
    }
}

/// Keys of one property of one object, in time order, as `(index in the list, time)`.
pub fn track(doc: &Value, id: &str, prop: &str) -> Vec<(usize, f64)> {
    let mut v: Vec<(usize, f64)> = keys(doc)
        .iter()
        .enumerate()
        .filter(|(_, k)| k["id"].as_str() == Some(id) && k["prop"].as_str() == Some(prop))
        .map(|(i, k)| (i, k["t"].as_f64().unwrap_or(0.0)))
        .collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

fn lerp(a: &Value, b: &Value, f: f64) -> Value {
    match (a.as_array(), b.as_array()) {
        (Some(_), Some(_)) => {
            let (x, y) = (vec3(a), vec3(b));
            json!([num(x[0] + (y[0] - x[0]) * f), num(x[1] + (y[1] - x[1]) * f), num(x[2] + (y[2] - x[2]) * f)])
        }
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => num(x + (y - x) * f),
            _ => if f >= 1.0 { b.clone() } else { a.clone() },
        },
    }
}

/// The value of a property at time `t`, as the animation will have it (ease ignored).
pub fn value_at(doc: &Value, id: &str, prop: &str, t: f64) -> Value {
    let Some(o) = obj(doc, id) else { return Value::Null };
    let mut prev = (0.0, base_value(o, prop));
    for (i, kt) in track(doc, id, prop) {
        let v = keys(doc)[i]["v"].clone();
        if t < kt {
            let span = (kt - prev.0).max(1e-6);
            return lerp(&prev.1, &v, ((t - prev.0) / span).clamp(0.0, 1.0));
        }
        prev = (kt, v);
    }
    prev.1
}

/// Set (or replace) the key of `prop` for `id` at time `t`.
pub fn set_key(doc: &mut Value, id: &str, prop: &str, t: f64, v: Value) -> usize {
    let t = (t * 100.0).round() / 100.0;
    let existing = track(doc, id, prop).into_iter().find(|(_, kt)| (kt - t).abs() < EPS).map(|(i, _)| i);
    let studio = &mut doc["studio"];
    if !studio.is_object() {
        *studio = json!({});
    }
    if !studio["keys"].is_array() {
        studio["keys"] = json!([]);
    }
    let list = studio["keys"].as_array_mut().unwrap();
    match existing {
        Some(i) => {
            list[i]["v"] = v;
            i
        }
        None => {
            list.push(json!({ "id": id, "prop": prop, "t": num(t), "v": v }));
            list.len() - 1
        }
    }
}

pub fn set_event(doc: &mut Value, id: &str, op: &str, t: f64) -> usize {
    let t = (t * 100.0).round() / 100.0;
    let studio = &mut doc["studio"];
    if !studio.is_object() {
        *studio = json!({});
    }
    if !studio["keys"].is_array() {
        studio["keys"] = json!([]);
    }
    let list = studio["keys"].as_array_mut().unwrap();
    list.push(json!({ "id": id, "prop": "event", "t": num(t), "op": op, "d": 1 }));
    list.len() - 1
}

/// Turn the keys into timeline steps that all start together (each waits for its own time).
pub fn compile(doc: &Value) -> Vec<Value> {
    let mut out = vec![];
    for o in doc["objects"].as_array().into_iter().flatten() {
        let Some(id) = o["id"].as_str() else { continue };
        for k in keys(doc).iter().filter(|k| k["id"].as_str() == Some(id) && k["prop"] == "event") {
            let op = k["op"].as_str().unwrap_or("create");
            let (t, d) = (k["t"].as_f64().unwrap_or(0.0), k["d"].as_f64().unwrap_or(1.0));
            let mut s = json!({ "op": op, "target": id, "duration": num(d.max(0.05)) });
            if t > 0.0 {
                s["delay"] = num(t);
            }
            out.push(s);
        }
        for (prop, _) in PROPS {
            let mut prev_t = 0.0;
            let mut prev = base_value(o, prop);
            for (i, t) in track(doc, id, prop) {
                let k = &keys(doc)[i];
                let v = k["v"].clone();
                let mut step = json!({ "target": id, "duration": num((t - prev_t).max(0.05)) });
                let changed = match *prop {
                    "pos" | "rot" => {
                        let (a, b) = (vec3(&prev), vec3(&v));
                        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                        step["op"] = json!(if *prop == "pos" { "move_by" } else { "rotate_by" });
                        step["by"] = json!([num(d[0]), num(d[1]), num(d[2])]);
                        d.iter().any(|x| x.abs() > 1e-9)
                    }
                    "scale" => {
                        step["op"] = json!("scale_to");
                        step["to"] = v.clone();
                        prev != v
                    }
                    "opacity" => {
                        step["op"] = json!("opacity_to");
                        step["to"] = v.clone();
                        prev != v
                    }
                    _ => {
                        step["op"] = json!("fill_to");
                        step["to"] = v.clone();
                        prev != v
                    }
                };
                if changed {
                    if prev_t > 0.0 {
                        step["delay"] = num(prev_t);
                    }
                    if let Some(e) = k.get("ease") {
                        step["ease"] = e.clone();
                    }
                    out.push(step);
                }
                prev = v;
                prev_t = t;
            }
        }
    }
    out
}

/// The timeline the engine plays: the sequential steps, with the keyframe steps alongside.
pub fn merged_timeline(doc: &Value) -> Vec<Value> {
    let legacy = doc["timeline"].as_array().cloned().unwrap_or_default();
    let keyed = compile(doc);
    match (legacy.is_empty(), keyed.is_empty()) {
        (_, true) => legacy,
        (true, false) => vec![json!({ "op": "all", "anims": keyed })],
        (false, false) => {
            let mut anims = vec![json!({ "op": "seq", "anims": legacy })];
            anims.extend(keyed);
            vec![json!({ "op": "all", "anims": anims })]
        }
    }
}

/// The document with the merged timeline in place of the editable steps, for the engine.
pub fn for_engine(doc: &Value) -> Value {
    let mut d = doc.clone();
    d["timeline"] = Value::Array(merged_timeline(doc));
    d
}

// ---- panels ------------------------------------------------------------------------------

use crate::ui::badge::{Badge, BadgeVariant};
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::scroll_area::ScrollArea;
use crate::ui::separator::Separator;
use crate::ui::theme::UiTheme;
use crate::ui::toggle::{Toggle, ToggleSize, ToggleVariant};
use crate::ui::tooltip::{AnchoredTooltip as _, text_tooltip};
use gpui_icons::{LucideIcon, lucide};

impl Studio {
    pub fn selected_id(&self) -> Option<String> {
        self.sel_obj.and_then(|i| self.doc["objects"][i]["id"].as_str().map(String::from))
    }

    fn near_zero(&self) -> bool {
        self.time < EPS as f32
    }

    /// Change a property at the playhead: a key when time is past zero, else the base value.
    pub fn animate_prop(&mut self, id: &str, prop: &str, v: Value) {
        let t = f64::from(self.time);
        if self.near_zero() || !self.autokey {
            self.write_base(id, prop, v);
        } else {
            let i = self.mutate(|d| set_key(d, id, prop, t, v));
            self.sel_key = Some(i);
        }
    }

    fn write_base(&mut self, id: &str, prop: &str, v: Value) {
        let Some(i) = object_ids(&self.doc).iter().position(|x| x == id) else { return };
        self.mutate(|d| {
            let o = &mut d["objects"][i];
            match prop {
                "pos" => {
                    let key = if o.get("at").is_some() { "at" } else if o.get("base_at").is_some() { "base_at" } else { "base_at" };
                    o[key] = v;
                }
                "rot" => o["rotated"] = v,
                "scale" => o["scaled"] = v,
                "opacity" => o["opacity"] = v,
                _ => o["fill"] = v,
            }
        });
    }

    fn key_nudge(&mut self, id: &str, prop: &str, comp: Option<usize>, dir: f64) {
        let cur = value_at(&self.doc, id, prop, f64::from(self.time));
        let step = match prop {
            "pos" => 10.0,
            "rot" => 15.0,
            "scale" => 0.25,
            _ => 0.1,
        };
        let v = match comp {
            Some(c) => {
                let mut a = vec3(&cur);
                a[c] += step * dir;
                json!([num(a[0]), num(a[1]), num(a[2])])
            }
            None => {
                let x = cur.as_f64().unwrap_or(1.0) + step * dir;
                num(if prop == "opacity" { x.clamp(0.0, 1.0) } else { x.max(0.0) })
            }
        };
        self.animate_prop(id, prop, v);
    }

    pub fn add_event(&mut self, op: &str) {
        let Some(id) = self.selected_id() else {
            self.status = "select an object first".into();
            return;
        };
        let t = f64::from(self.time);
        let i = self.mutate(|d| set_event(d, &id, op, t));
        self.sel_key = Some(i);
    }

    pub fn delete_key(&mut self, i: usize) {
        self.mutate(|d| {
            if let Some(a) = d["studio"]["keys"].as_array_mut() {
                if i < a.len() {
                    a.remove(i);
                }
            }
        });
        self.sel_key = None;
    }

    fn edit_key(&mut self, i: usize, f: impl FnOnce(&mut Value)) {
        self.mutate(|d| {
            if let Some(k) = d["studio"]["keys"].get_mut(i) {
                f(k);
            }
        });
    }

    pub fn commit_animate_edit(&mut self) {
        let Some((id, prop, comp, buf)) = self.animate_edit.take() else { return };
        let Ok(val) = buf.trim().parse::<f64>() else {
            self.status = format!("{buf:?} is not a number");
            return;
        };
        let cur = value_at(&self.doc, &id, prop, f64::from(self.time));
        let v = match comp {
            Some(c) => {
                let mut a = vec3(&cur);
                a[c] = val;
                json!([num(a[0]), num(a[1]), num(a[2])])
            }
            None => num(if prop == "opacity" { val.clamp(0.0, 1.0) } else { val.max(0.0) }),
        };
        self.animate_prop(&id, prop, v);
    }

    /// Bottom floating dock controls for the Animate bench.
    pub fn animate_dock_items(&self, cx: &mut Context<Self>) -> Div {
        let sel = self.sel_obj.is_some();
        let k = self.sel_key;
        let mut row = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Toggle::new("dock-autokey")
                    .size(ToggleSize::Sm)
                    .variant(ToggleVariant::Outline)
                    .pressed(self.autokey)
                    .aria_label("Auto-key")
                    .child(lucide(LucideIcon::Diamond).size(px(13.)))
                    .child("Auto-key")
                    .anchored_tooltip(|_, cx| text_tooltip("Auto-key property changes at playhead".into(), cx))
                    .on_change(cx.listener(|s, v: &bool, _, cx| {
                        s.autokey = *v;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("dock-kdel")
                    .size(ButtonSize::IconSm)
                    .variant(ButtonVariant::Ghost)
                    .disabled(k.is_none())
                    .aria_label("Delete selected key")
                    .child(lucide(LucideIcon::Trash2).size(px(14.)))
                    .anchored_tooltip(|_, cx| text_tooltip("Delete selected keyframe".into(), cx))
                    .on_click(self.click(cx, move |s| {
                        if let Some(i) = k {
                            s.delete_key(i);
                        }
                    })),
            )
            .child(Separator::new("dock-anim-sep").vertical().h(px(18.)).mx_1());

        for (op, label) in EVENTS {
            let op: &'static str = op;
            row = row.child(
                Button::new(sid(format!("dock-ev-{op}")))
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Ghost)
                    .disabled(!sel)
                    .child(lucide(LucideIcon::Sparkles).size(px(13.)))
                    .label(*label)
                    .anchored_tooltip(move |_, cx| {
                        text_tooltip(format!("Add {label} event at playhead").into(), cx)
                    })
                    .on_click(self.click(cx, move |s| s.add_event(op))),
            );
        }
        row
    }

    fn anim_num_box(
        &self,
        id: &str,
        prop: &'static str,
        comp: Option<usize>,
        val: f64,
        w: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = UiTheme::read(cx).colors;
        let editing = self
            .animate_edit
            .as_ref()
            .is_some_and(|(eid, ep, ec, _)| eid == id && *ep == prop && *ec == comp);
        let shown = if editing {
            format!("{}▏", self.animate_edit.as_ref().unwrap().3)
        } else {
            fmt_num(val)
        };
        let id_owned = id.to_string();
        let initial = fmt_num(val);
        let tag = comp.map_or_else(|| "s".to_string(), |c| c.to_string());
        div()
            .id(sid(format!("kfn-{prop}-{tag}")))
            .min_w(px(w))
            .px_1()
            .py_0p5()
            .rounded_md()
            .text_xs()
            .text_center()
            .cursor_text()
            .bg(c.background)
            .text_color(c.foreground)
            .border_1()
            .border_color(if editing { c.ring } else { c.input })
            .on_click(self.click(cx, move |s| {
                s.commit_edit();
                s.commit_animate_edit();
                s.animate_edit = Some((id_owned.clone(), prop, comp, initial.clone()));
            }))
            .child(shown)
    }

    /// Right-hand panel of the Animate workspace: the selected object's animatable properties.
    pub fn animate_panel(&self, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let mut col = div().flex().flex_col().gap_2();
        let Some(id) = self.selected_id() else {
            return col
                .child(heading("Animate", cx))
                .child(div().text_xs().text_color(c.muted_foreground).child(
                    "Select an object, move the playhead, then edit values or drag the part in the viewport to set keyframes. Time 0 edits the starting pose.",
                ));
        };
        let t = f64::from(self.time);
        col = col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).child(id.clone()))
                .child(Badge::new(format!("@ {t:.2}s")).variant(BadgeVariant::Secondary)),
        );
        col = col.child(Separator::new("anim-top-sep"));

        for (prop, label) in PROPS {
            let cur = value_at(&self.doc, &id, prop, t);
            let tr = track(&self.doc, &id, prop);
            let keyed_here = tr.iter().any(|(_, kt)| (kt - t).abs() < EPS);
            let prop_s: &'static str = prop;
            let mut ctrl = div().flex().flex_wrap().items_center().gap_1();
            if *prop == "fill" {
                let cur_s = cur.as_str().unwrap_or("").to_string();
                for (name, hex) in COLORS {
                    let (id1, val) = (id.clone(), json!(name));
                    ctrl = ctrl.child(
                        div()
                            .id(sid(format!("kf-{prop}-{name}")))
                            .size(px(16.0))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgb(*hex))
                            .border_2()
                            .border_color(if *name == cur_s { c.foreground } else { c.border })
                            .on_click(self.click(cx, move |s| s.animate_prop(&id1, prop_s, val.clone()))),
                    );
                }
            } else if matches!(*prop, "pos" | "rot") {
                let a = vec3(&cur);
                for (ci, axis) in ["x", "y", "z"].iter().enumerate() {
                    let (id1, id2) = (id.clone(), id.clone());
                    ctrl = ctrl
                        .child(div().text_xs().text_color(c.muted_foreground).child(*axis))
                        .child(
                            Button::new(sid(format!("kf-{prop}-{ci}-")))
                                .size(ButtonSize::IconXs)
                                .variant(ButtonVariant::Secondary)
                                .aria_label(format!("Decrease {prop} {axis}"))
                                .child(lucide(LucideIcon::Minus).size(px(11.)))
                                .on_click(self.click(cx, move |s| s.key_nudge(&id1, prop_s, Some(ci), -1.0))),
                        )
                        .child(self.anim_num_box(&id, prop_s, Some(ci), a[ci], 38.0, cx))
                        .child(
                            Button::new(sid(format!("kf-{prop}-{ci}+")))
                                .size(ButtonSize::IconXs)
                                .variant(ButtonVariant::Secondary)
                                .aria_label(format!("Increase {prop} {axis}"))
                                .child(lucide(LucideIcon::Plus).size(px(11.)))
                                .on_click(self.click(cx, move |s| s.key_nudge(&id2, prop_s, Some(ci), 1.0))),
                        );
                }
            } else {
                let (id1, id2) = (id.clone(), id.clone());
                ctrl = ctrl
                    .child(
                        Button::new(sid(format!("kf-{prop}-")))
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Secondary)
                            .aria_label(format!("Decrease {prop}"))
                            .child(lucide(LucideIcon::Minus).size(px(11.)))
                            .on_click(self.click(cx, move |s| s.key_nudge(&id1, prop_s, None, -1.0))),
                    )
                    .child(self.anim_num_box(&id, prop_s, None, cur.as_f64().unwrap_or(1.0), 44.0, cx))
                    .child(
                        Button::new(sid(format!("kf-{prop}+")))
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Secondary)
                            .aria_label(format!("Increase {prop}"))
                            .child(lucide(LucideIcon::Plus).size(px(11.)))
                            .on_click(self.click(cx, move |s| s.key_nudge(&id2, prop_s, None, 1.0))),
                    );
            }
            let id3 = id.clone();
            let cur2 = cur.clone();
            let key_btn = Button::new(sid(format!("kf-key-{prop}")))
                .size(ButtonSize::IconXs)
                .variant(ButtonVariant::Ghost)
                .aria_label(format!("Key {prop} at playhead"))
                .child(
                    lucide(LucideIcon::Diamond)
                        .size(px(13.))
                        .text_color(if keyed_here { c.warning } else { c.muted_foreground }),
                )
                .anchored_tooltip(|_, cx| text_tooltip("Set keyframe at playhead".into(), cx))
                .on_click(self.click(cx, move |s| {
                    let t = f64::from(s.time);
                    let i = s.mutate(|d| set_key(d, &id3, prop_s, t, cur2.clone()));
                    s.sel_key = Some(i);
                }));
            col = col.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .py_0p5()
                    .child(div().w(px(58.0)).flex_none().pt_1().text_xs().text_color(c.muted_foreground).child(*label))
                    .child(div().flex_1().child(ctrl))
                    .child(key_btn),
            );
        }

        if let Some(i) = self.sel_key.filter(|i| *i < keys(&self.doc).len()) {
            let k = &keys(&self.doc)[i];
            let is_event = k["prop"] == "event";
            col = col
                .child(Separator::new("anim-key-sep"))
                .child(heading(
                    &format!(
                        "Selected key · {} @ {:.2}s",
                        k["prop"].as_str().unwrap_or(""),
                        k["t"].as_f64().unwrap_or(0.0)
                    ),
                    cx,
                ));
            let row = div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(
                    Button::new("kt-")
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Secondary)
                        .label("◀ 0.1s")
                        .on_click(self.click(cx, move |s| {
                            s.edit_key(i, |k| k["t"] = num((k["t"].as_f64().unwrap_or(0.0) - 0.1).max(0.0)))
                        })),
                )
                .child(
                    Button::new("kt+")
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Secondary)
                        .label("0.1s ▶")
                        .on_click(self.click(cx, move |s| {
                            s.edit_key(i, |k| k["t"] = num(k["t"].as_f64().unwrap_or(0.0) + 0.1))
                        })),
                )
                .child(
                    Button::new("kdel")
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Destructive)
                        .label("Delete")
                        .on_click(self.click(cx, move |s| s.delete_key(i))),
                );
            col = col.child(row);
            if is_event {
                let d = k["d"].as_f64().unwrap_or(1.0);
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().text_xs().text_color(c.muted_foreground).child("Length"))
                        .child(
                            Button::new("kd-")
                                .size(ButtonSize::IconXs)
                                .variant(ButtonVariant::Secondary)
                                .aria_label("Decrease event length")
                                .child(lucide(LucideIcon::Minus).size(px(11.)))
                                .on_click(self.click(cx, move |s| {
                                    s.edit_key(i, |k| k["d"] = num((d - 0.25).max(0.25)))
                                })),
                        )
                        .child(div().text_xs().px_1().child(format!("{d:.2}s")))
                        .child(
                            Button::new("kd+")
                                .size(ButtonSize::IconXs)
                                .variant(ButtonVariant::Secondary)
                                .aria_label("Increase event length")
                                .child(lucide(LucideIcon::Plus).size(px(11.)))
                                .on_click(self.click(cx, move |s| s.edit_key(i, |k| k["d"] = num(d + 0.25)))),
                        ),
                );
            } else {
                let cur = k["ease"].as_str().unwrap_or("smooth").to_string();
                let mut eases = div().flex().flex_wrap().gap_1();
                for e in EASES {
                    let e: &'static str = e;
                    eases = eases.child(
                        Button::new(sid(format!("ke-{e}")))
                            .size(ButtonSize::Xs)
                            .variant(if e == cur {
                                ButtonVariant::Default
                            } else {
                                ButtonVariant::Secondary
                            })
                            .label(e)
                            .on_click(self.click(cx, move |s| s.edit_key(i, |k| k["ease"] = json!(e)))),
                    );
                }
                col = col
                    .child(div().text_xs().text_color(c.muted_foreground).child("Easing into this key"))
                    .child(eases);
            }
        }
        col
    }

    /// The dope sheet: one row per animated property, a diamond for every key.
    pub fn dopesheet(&self, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let dur = self.fig.as_ref().map_or(1.0, |f| f.duration).max(0.1);
        let frac = |t: f64| gpui::relative((t as f32 / dur).clamp(0.0, 1.0));
        let mut rows: Vec<(String, String, String)> = vec![]; // id, prop, label
        for k in keys(&self.doc) {
            let (id, prop) = (k["id"].as_str().unwrap_or("").to_string(), k["prop"].as_str().unwrap_or("").to_string());
            if !rows.iter().any(|r| r.0 == id && r.1 == prop) {
                let label = format!("{id} · {}", if prop == "event" { "appear" } else { &prop });
                rows.push((id, prop, label));
            }
        }
        rows.sort_by(|a, b| a.2.cmp(&b.2));
        let mut sheet = div().flex().flex_col().gap_1();
        if rows.is_empty() {
            sheet = sheet.child(div().text_xs().text_color(c.muted_foreground).p_2().child("No keyframes yet. Select an object, move the playhead, and edit a property in the right panel."));
        }
        for (n, (id, prop, label)) in rows.iter().enumerate() {
            let mut lane = div()
                .relative()
                .flex_1()
                .h(px(22.0))
                .rounded_sm()
                .bg(c.background)
                .border_1()
                .border_color(c.border);
            for (i, k) in keys(&self.doc).iter().enumerate() {
                if k["id"].as_str() != Some(id) || k["prop"].as_str() != Some(prop) {
                    continue;
                }
                let t = k["t"].as_f64().unwrap_or(0.0);
                let on = self.sel_key == Some(i);
                let id1 = id.clone();
                lane = lane.child(
                    div()
                        .id(sid(format!("dk-{i}")))
                        .absolute()
                        .top(px(1.0))
                        .left(frac(t))
                        .ml(px(-10.0))
                        .size(px(20.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(self.click(cx, move |s| {
                            s.sel_key = Some(i);
                            s.select_obj_by_name(&id1);
                            s.inspector_tab = "object";
                            s.time = t as f32;
                            s.playing = false;
                        }))
                        .child(
                            lucide(LucideIcon::Diamond)
                                .size(px(13.))
                                .text_color(if on { c.primary } else { c.warning }),
                        ),
                );
            }
            lane = lane.child(div().absolute().top_0().h_full().w(px(2.0)).left(frac(f64::from(self.time))).bg(c.primary));
            sheet = sheet.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().id(sid(format!("dr-{n}"))).w(px(160.0)).flex_none().text_xs().text_color(c.muted_foreground).truncate().child(label.clone()))
                    .child(lane),
            );
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_1p5()
            .bg(c.card)
            .text_color(c.card_foreground)
            .border_t_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(c.muted_foreground).child("DOPE SHEET"))
                    .child(div().text_xs().text_color(c.muted_foreground).child("Click a diamond to jump and edit")),
            )
            .child(ScrollArea::new("dope-scroll").max_h(px(120.0)).child(sheet))
            .when(self.doc["timeline"].as_array().is_some_and(|t| !t.is_empty()), |d| d.child(self.timeline_panel(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Value {
        json!({ "width": 400, "height": 300,
            "objects": [{ "id": "a", "kind": "cube", "size": 40, "base_at": [0, 0, 0] }],
            "timeline": [] })
    }

    #[test]
    fn keys_compile_to_deltas_with_delays() {
        let mut d = doc();
        set_key(&mut d, "a", "pos", 1.0, json!([100, 0, 0]));
        set_key(&mut d, "a", "pos", 3.0, json!([100, 50, 0]));
        let steps = compile(&d);
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["op"], "move_by");
        assert_eq!(steps[0]["by"], json!([100, 0, 0]));
        assert_eq!(steps[0]["duration"], 1);
        assert!(steps[0].get("delay").is_none());
        assert_eq!(steps[1]["by"], json!([0, 50, 0]));
        assert_eq!(steps[1]["delay"], 1);
        assert_eq!(steps[1]["duration"], 2);
    }

    #[test]
    fn values_interpolate_between_keys_and_hold_after() {
        let mut d = doc();
        set_key(&mut d, "a", "pos", 2.0, json!([100, 0, 0]));
        assert_eq!(value_at(&d, "a", "pos", 1.0), json!([50, 0, 0]));
        assert_eq!(value_at(&d, "a", "pos", 9.0), json!([100, 0, 0]));
        assert_eq!(value_at(&d, "a", "opacity", 1.0), json!(1));
    }

    #[test]
    fn setting_a_key_at_the_same_time_replaces_it() {
        let mut d = doc();
        let a = set_key(&mut d, "a", "opacity", 1.0, json!(0.5));
        let b = set_key(&mut d, "a", "opacity", 1.01, json!(0.2));
        assert_eq!(a, b);
        assert_eq!(keys(&d).len(), 1);
        assert_eq!(keys(&d)[0]["v"], json!(0.2));
    }

    #[test]
    fn a_figure_with_keys_builds_and_lasts_as_long_as_the_last_key() {
        use rough_animations::spec::Spec;
        let mut d = doc();
        set_event(&mut d, "a", "create", 0.0);
        set_key(&mut d, "a", "pos", 2.5, json!([60, 0, 0]));
        set_key(&mut d, "a", "fill", 3.0, json!("rose"));
        let spec = Spec::parse(&for_engine(&d).to_string()).unwrap();
        let built = spec.build().unwrap();
        assert!((built.stage.duration() - 3.0).abs() < 0.2, "{}", built.stage.duration());
    }

    #[test]
    fn existing_steps_play_alongside_keys() {
        let mut d = doc();
        d["timeline"] = json!([{ "op": "create", "target": "a" }]);
        set_key(&mut d, "a", "opacity", 2.0, json!(0.0));
        let t = merged_timeline(&d);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0]["op"], "all");
        assert_eq!(t[0]["anims"].as_array().unwrap().len(), 2);
    }
}
