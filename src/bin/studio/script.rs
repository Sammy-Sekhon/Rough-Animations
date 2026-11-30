//! The script workspace: a code editor and a Rhai interpreter whose functions build the scene.
//!
//! A script edits a copy of the document and the result replaces it in one undoable step, so a
//! script can add to what you drew by hand or start over with `clear()`. Creating an object with
//! an id that already exists replaces it, so running a script twice gives the same scene.

use crate::keyframes::{set_event, set_key};
use crate::sketch::extrude_value;
use crate::*;
use rhai::{Dynamic, Engine, EvalAltResult};
use std::cell::RefCell;

type Res = Result<(), Box<EvalAltResult>>;

fn f(d: &Dynamic) -> f64 {
    d.as_float().ok().or_else(|| d.as_int().ok().map(|i| i as f64)).unwrap_or(0.0)
}

fn n(d: &Dynamic) -> Value {
    num(f(d))
}

fn upsert(doc: &mut Value, o: Value) {
    let id = o["id"].as_str().unwrap_or("").to_string();
    if !doc["objects"].is_array() {
        doc["objects"] = json!([]);
    }
    let list = doc["objects"].as_array_mut().unwrap();
    match list.iter().position(|x| x["id"].as_str() == Some(id.as_str())) {
        Some(i) => list[i] = o,
        None => list.push(o),
    }
}

fn find<'a>(doc: &'a mut Value, id: &str) -> Result<&'a mut Value, Box<EvalAltResult>> {
    doc["objects"]
        .as_array_mut()
        .and_then(|a| a.iter_mut().find(|o| o["id"].as_str() == Some(id)))
        .ok_or_else(|| format!("there is no object named {id:?}; create it before changing it").into())
}

#[derive(Debug)]
pub struct Outcome {
    pub doc: Value,
    pub output: Vec<String>,
}

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub output: Vec<String>,
}

macro_rules! reg {
    ($engine:expr, $state:expr, $name:literal, |$doc:ident $(, $arg:ident : $ty:ty)*| $body:block) => {{
        let st = $state.clone();
        $engine.register_fn($name, move |$($arg: $ty),*| -> Res {
            let mut $doc = st.borrow_mut();
            let $doc = &mut *$doc;
            let r: Result<(), Box<EvalAltResult>> = (|| $body)();
            r
        });
    }};
}

/// Run `src` against a copy of `doc`.
pub fn run(doc: &Value, src: &str) -> Result<Outcome, Failure> {
    let state = Rc::new(RefCell::new(doc.clone()));
    let out = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut engine = Engine::new();
    engine.set_max_operations(3_000_000);
    engine.set_max_call_levels(48);
    engine.set_max_expr_depths(64, 32);
    engine.set_max_string_size(100_000);
    engine.set_max_array_size(50_000);
    {
        let o = out.clone();
        engine.on_print(move |s| o.borrow_mut().push(s.to_string()));
    }

    reg!(engine, state, "clear", |d| {
        d["objects"] = json!([]);
        d["timeline"] = json!([]);
        if let Some(s) = d["studio"].as_object_mut() {
            s.remove("keys");
        }
        Ok(())
    });
    reg!(engine, state, "size", |d, w: Dynamic, h: Dynamic| {
        d["width"] = n(&w);
        d["height"] = n(&h);
        Ok(())
    });
    reg!(engine, state, "theme", |d, name: &str| {
        d["theme"] = json!(name);
        Ok(())
    });
    reg!(engine, state, "view", |d, yaw: Dynamic, tilt: Dynamic| {
        d["yaw"] = n(&yaw);
        d["tilt"] = n(&tilt);
        Ok(())
    });
    reg!(engine, state, "zoom", |d, z: Dynamic| {
        d["zoom"] = n(&z);
        Ok(())
    });
    reg!(engine, state, "add", |d, map: Dynamic| {
        let o: Value = rhai::serde::from_dynamic(&map)?;
        if o["id"].as_str().is_none() || o["kind"].as_str().is_none() {
            return Err("add({..}) needs an `id` and a `kind`".into());
        }
        upsert(d, o);
        Ok(())
    });

    // Shapes. Each takes an id first; later calls (`fill`, `at`, ...) refer to it.
    reg!(engine, state, "cuboid", |d, id: &str, w: Dynamic, h: Dynamic, dp: Dynamic| {
        let mut o = template("cuboid", id);
        o["size"] = json!([n(&w), n(&h), n(&dp)]);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "cube", |d, id: &str, s: Dynamic| {
        let mut o = template("cube", id);
        o["size"] = n(&s);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "cylinder", |d, id: &str, r: Dynamic, h: Dynamic| {
        let mut o = template("cylinder", id);
        o["radius"] = n(&r);
        o["height"] = n(&h);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "cone", |d, id: &str, r: Dynamic, h: Dynamic| {
        let mut o = template("cone", id);
        o["radius"] = n(&r);
        o["height"] = n(&h);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "sphere", |d, id: &str, r: Dynamic| {
        let mut o = template("sphere", id);
        o["radius"] = n(&r);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "circle", |d, id: &str, r: Dynamic| {
        let mut o = template("circle", id);
        o["radius"] = n(&r);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "rect", |d, id: &str, w: Dynamic, h: Dynamic| {
        let mut o = template("rect", id);
        o["width"] = n(&w);
        o["height"] = n(&h);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "ngon", |d, id: &str, sides: Dynamic, r: Dynamic| {
        let mut o = template("ngon", id);
        o["sides"] = json!(f(&sides).max(3.0) as i64);
        o["radius"] = n(&r);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "star", |d, id: &str, points: Dynamic, outer: Dynamic, inner: Dynamic| {
        let mut o = template("star", id);
        o["points"] = json!(f(&points).max(3.0) as i64);
        o["outer"] = n(&outer);
        o["inner"] = n(&inner);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "text", |d, id: &str, s: &str| {
        let mut o = template("text", id);
        o["text"] = json!(s);
        upsert(d, o);
        Ok(())
    });
    reg!(engine, state, "extrude", |d, id: &str, h: Dynamic| {
        let o = find(d, id)?;
        match extrude_value(o, f(&h)) {
            Some(p) => *o = p,
            None => return Err(format!("{id:?} is not a flat sketch (rect, circle, ngon, star, polygon)").into()),
        }
        Ok(())
    });

    // Placement and look.
    reg!(engine, state, "at", |d, id: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
        let o = find(d, id)?;
        o.as_object_mut().map(|m| m.shift_remove("base_at"));
        o["at"] = json!([n(&x), n(&y), n(&z)]);
        Ok(())
    });
    reg!(engine, state, "base_at", |d, id: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
        let o = find(d, id)?;
        // A flat sketch keeps its position in `at`; solids stand on `base_at`.
        let key = if o.get("at").is_some() && o["kind"] != "prism" { "at" } else { "base_at" };
        o[key] = json!([n(&x), n(&y), n(&z)]);
        Ok(())
    });
    reg!(engine, state, "fill", |d, id: &str, c: &str| {
        find(d, id)?["fill"] = json!(c);
        Ok(())
    });
    reg!(engine, state, "stroke", |d, id: &str, c: &str| {
        find(d, id)?["stroke"] = json!(c);
        Ok(())
    });
    reg!(engine, state, "opacity", |d, id: &str, v: Dynamic| {
        find(d, id)?["opacity"] = n(&v);
        Ok(())
    });
    reg!(engine, state, "rotate", |d, id: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
        find(d, id)?["rotated"] = json!([n(&x), n(&y), n(&z)]);
        Ok(())
    });
    reg!(engine, state, "scale", |d, id: &str, s: Dynamic| {
        find(d, id)?["scaled"] = n(&s);
        Ok(())
    });
    reg!(engine, state, "set", |d, id: &str, key: &str, v: Dynamic| {
        find(d, id)?[key] = rhai::serde::from_dynamic::<Value>(&v)?;
        Ok(())
    });

    // Animation: keyframes and appear events.
    reg!(engine, state, "key", |d, id: &str, prop: &str, t: Dynamic, v: Dynamic| {
        find(d, id)?;
        if !crate::keyframes::PROPS.iter().any(|(p, _)| *p == prop) {
            return Err(format!("unknown property {prop:?}: use pos, rot, scale, opacity or fill").into());
        }
        let v: Value = rhai::serde::from_dynamic(&v)?;
        set_key(d, id, prop, f(&t), v);
        Ok(())
    });
    reg!(engine, state, "appear", |d, id: &str, t: Dynamic, op: &str| {
        find(d, id)?;
        set_event(d, id, op, f(&t));
        Ok(())
    });
    reg!(engine, state, "appear", |d, id: &str, t: Dynamic, op: &str, len: Dynamic| {
        find(d, id)?;
        let i = set_event(d, id, op, f(&t));
        d["studio"]["keys"][i]["d"] = n(&len);
        Ok(())
    });

    match engine.run(src) {
        Ok(()) => {
            let doc = state.borrow().clone();
            let output = out.borrow().clone();
            Ok(Outcome { doc, output })
        }
        Err(e) => Err(Failure { message: e.to_string(), output: out.borrow().clone() }),
    }
}

// ---- editor ------------------------------------------------------------------------------

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "Ring of towers",
        "// A ring of towers that grow in one after another.\nclear();\nlet n = 8;\nfor i in 0..n {\n    let a = i * 2.0 * PI() / n;\n    let id = \"tower\" + i;\n    cuboid(id, 30, 40 + i * 10, 30);\n    base_at(id, cos(a) * 160, 0, sin(a) * 160);\n    fill(id, if i % 2 == 0 { \"purple\" } else { \"mint\" });\n    appear(id, i * 0.25, \"create\");\n}\n",
    ),
    (
        "Bouncing ball",
        "// Keyframes: the ball hops along the floor.\nclear();\nsphere(\"ball\", 30);\nbase_at(\"ball\", -180, 0, 0);\nfill(\"ball\", \"rose\");\nappear(\"ball\", 0.0, \"fade_in\", 0.5);\nfor i in 1..6 {\n    let up = if i % 2 == 1 { 110 } else { 0 };\n    key(\"ball\", \"pos\", i * 0.6, [-180 + i * 70, up, 0]);\n}\nkey(\"ball\", \"fill\", 3.0, \"sky\");\n",
    ),
    (
        "Staircase",
        "// Sketch a rectangle, extrude it, repeat.\nclear();\nfor i in 0..6 {\n    let id = \"step\" + i;\n    rect(id, 80, 50);\n    at(id, i * 50 - 125, 0, 0);\n    extrude(id, 20 + i * 20);\n    fill(id, \"sky\");\n    appear(id, i * 0.3, \"create\");\n}\nview(30, 35);\n",
    ),
];

const KEYWORDS: &[&str] =
    &["let", "const", "fn", "if", "else", "for", "in", "while", "loop", "return", "break", "continue", "true", "false", "switch"];

/// Split a line into coloured pieces for display.
pub fn highlight(line: &str) -> Vec<(String, u32)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out: Vec<(String, u32)> = vec![];
    let mut i = 0;
    let push = |out: &mut Vec<(String, u32)>, s: String, c: u32| out.push((s, c));
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            push(&mut out, chars[i..].iter().collect(), 0x6c6c82);
            break;
        } else if c == '"' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '"' {
                j += 1;
            }
            let end = (j + 1).min(chars.len());
            push(&mut out, chars[i..end].iter().collect(), 0x7ee0a0);
            i = end;
        } else if c.is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                j += 1;
            }
            push(&mut out, chars[i..j].iter().collect(), 0xffb86c);
            i = j;
        } else if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let w: String = chars[i..j].iter().collect();
            let call = chars.get(j) == Some(&'(');
            let color = if KEYWORDS.contains(&w.as_str()) {
                0xc792ea
            } else if call {
                0x82aaff
            } else {
                0xe8e8f0
            };
            push(&mut out, w, color);
            i = j;
        } else {
            let mut j = i;
            while j < chars.len() && !(chars[j].is_alphanumeric() || matches!(chars[j], '_' | '"' | '/')) {
                j += 1;
            }
            let j = j.max(i + 1);
            push(&mut out, chars[i..j].iter().collect(), 0xa0a0b8);
            i = j;
        }
    }
    out
}

const LINE_H: f32 = 18.0;
const CHAR_W: f32 = 7.22;
const GUTTER: f32 = 44.0;

impl Studio {
    fn lines(&self) -> Vec<&str> {
        self.script.split('\n').collect()
    }

    fn byte_at(&self, ch: usize) -> usize {
        self.script.char_indices().nth(ch).map_or(self.script.len(), |(b, _)| b)
    }

    pub fn cursor_rc(&self) -> (usize, usize) {
        let before: String = self.script.chars().take(self.cursor).collect();
        let row = before.matches('\n').count();
        let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count());
        (row, col)
    }

    fn set_rc(&mut self, row: usize, col: usize) {
        let lines = self.lines();
        let row = row.min(lines.len() - 1);
        let col = col.min(lines[row].chars().count());
        let start: usize = lines[..row].iter().map(|l| l.chars().count() + 1).sum();
        self.cursor = start + col;
    }

    fn insert(&mut self, s: &str) {
        let b = self.byte_at(self.cursor);
        self.script.insert_str(b, s);
        self.cursor += s.chars().count();
    }

    pub fn script_click(&mut self, p: Point<Pixels>) {
        let b = self.script_bounds.get();
        let x = f32::from(p.x - b.origin.x) - GUTTER;
        let y = f32::from(p.y - b.origin.y);
        let row = self.script_scroll + (y / LINE_H).floor().max(0.0) as usize;
        let col = (x / CHAR_W).round().max(0.0) as usize;
        self.set_rc(row, col);
        self.script_focused = true;
    }

    fn keep_cursor_visible(&mut self) {
        let b = self.script_bounds.get();
        let vis = ((f32::from(b.size.height) / LINE_H).floor() as usize).max(3) - 1;
        let (row, _) = self.cursor_rc();
        if row < self.script_scroll {
            self.script_scroll = row;
        } else if row > self.script_scroll + vis {
            self.script_scroll = row - vis;
        }
    }

    pub fn script_scroll_by(&mut self, dy: f32) {
        let max = self.lines().len().saturating_sub(1);
        let step = (dy / LINE_H).round() as isize;
        self.script_scroll = (self.script_scroll as isize - step).clamp(0, max as isize) as usize;
    }

    /// Handle a key while the editor has focus. Returns true if the key was used.
    pub fn script_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if m.platform {
            match ks.key.as_str() {
                "enter" => self.run_script(),
                "v" => {
                    if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        self.insert(&t.replace('\r', ""));
                    }
                }
                "s" => self.save(),
                "z" => self.undo(),
                _ => return false,
            }
            self.script_dirty = true;
            self.keep_cursor_visible();
            return true;
        }
        let (row, col) = self.cursor_rc();
        match ks.key.as_str() {
            "escape" => {
                self.script_focused = false;
                return true;
            }
            "left" => self.cursor = self.cursor.saturating_sub(1),
            "right" => self.cursor = (self.cursor + 1).min(self.script.chars().count()),
            "up" => self.set_rc(row.saturating_sub(1), col),
            "down" => self.set_rc(row + 1, col),
            "home" => self.set_rc(row, 0),
            "end" => self.set_rc(row, usize::MAX),
            "backspace" => {
                if self.cursor > 0 {
                    let b = self.byte_at(self.cursor - 1);
                    let e = self.byte_at(self.cursor);
                    self.script.replace_range(b..e, "");
                    self.cursor -= 1;
                    self.script_dirty = true;
                }
            }
            "delete" => {
                if self.cursor < self.script.chars().count() {
                    let b = self.byte_at(self.cursor);
                    let e = self.byte_at(self.cursor + 1);
                    self.script.replace_range(b..e, "");
                    self.script_dirty = true;
                }
            }
            "tab" => {
                self.insert("    ");
                self.script_dirty = true;
            }
            "enter" => {
                let line = self.lines()[row].to_string();
                let mut indent: String = line.chars().take_while(|c| *c == ' ').collect();
                if line.trim_end().ends_with('{') {
                    indent.push_str("    ");
                }
                self.insert(&format!("\n{indent}"));
                self.script_dirty = true;
            }
            _ => match &ks.key_char {
                Some(c) if !m.control => {
                    self.insert(c);
                    self.script_dirty = true;
                }
                _ => return false,
            },
        }
        self.keep_cursor_visible();
        true
    }

    pub fn run_script(&mut self) {
        let src = self.script.clone();
        match run(&self.doc, &src) {
            Ok(o) => {
                let changed = o.doc != self.doc;
                if changed {
                    self.mutate(|d| *d = o.doc);
                }
                self.sel_obj = self.sel_obj.filter(|i| *i < self.doc["objects"].as_array().map_or(0, Vec::len));
                self.sel_step = None;
                self.sel_key = None;
                self.script_out = o.output.into_iter().map(|l| (l, false)).collect();
                let n = self.doc["objects"].as_array().map_or(0, Vec::len);
                self.script_out.push((format!("ok · {n} objects"), false));
                self.status = "script ran".into();
            }
            Err(e) => {
                self.script_out = e.output.into_iter().map(|l| (l, false)).collect();
                self.script_out.push((e.message.clone(), true));
                self.status = format!("script error: {}", e.message);
            }
        }
    }

    /// Bottom floating dock controls for the Script bench.
    pub fn script_dock_items(&self, cx: &mut Context<Self>) -> Div {
        use crate::ui::button::{Button, ButtonSize, ButtonVariant};
        use crate::ui::separator::Separator;
        use crate::ui::tooltip::{AnchoredTooltip as _, text_tooltip};
        use gpui_icons::{LucideIcon, lucide};

        let mut row = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("dock-run")
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Default)
                    .child(lucide(LucideIcon::Play).size(px(13.)))
                    .label("Run")
                    .anchored_tooltip(|_, cx| text_tooltip("Run script (Cmd-Enter)".into(), cx))
                    .on_click(self.click(cx, |s| s.run_script())),
            )
            .child(Separator::new("dock-script-sep").vertical().h(px(18.)).mx_1());
        for (i, (name, _)) in EXAMPLES.iter().enumerate() {
            row = row.child(
                Button::new(sid(format!("dock-ex-{i}")))
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Ghost)
                    .child(lucide(LucideIcon::Sparkles).size(px(12.)))
                    .label(*name)
                    .on_click(self.click(cx, move |s| {
                        s.script = EXAMPLES[i].1.to_string();
                        s.cursor = 0;
                        s.script_scroll = 0;
                        s.script_dirty = true;
                    })),
            );
        }
        row
    }

    pub fn script_panel(&self, cx: &mut Context<Self>) -> Div {
        use crate::ui::badge::{Badge, BadgeVariant};
        use crate::ui::button::{Button, ButtonSize, ButtonVariant};
        use crate::ui::scroll_area::ScrollArea;
        use crate::ui::separator::Separator;
        use crate::ui::theme::{ThemeMode, UiTheme};
        use gpui::ScrollEvent;
        use gpui_icons::{LucideIcon, lucide};

        let theme = UiTheme::read(cx).clone();
        let c = theme.colors;
        let light = theme.mode == ThemeMode::Light;
        let (crow, ccol) = self.cursor_rc();
        let b = self.script_bounds.get();
        let vis = ((f32::from(b.size.height) / LINE_H).ceil() as usize).max(30) + 1;
        let mut code = div().flex().flex_col();
        for (row, line) in self.lines().iter().enumerate().skip(self.script_scroll).take(vis) {
            let mut text = div().flex().whitespace_nowrap();
            for (seg, color) in highlight(line) {
                let seg_color: gpui::Rgba = match color {
                    0xe8e8f0 => c.foreground,
                    0x6c6c82 | 0xa0a0b8 => c.muted_foreground,
                    0x7ee0a0 if light => gpui::rgb(0x15803d).into(),
                    0xffb86c if light => gpui::rgb(0xb45309).into(),
                    0xc792ea if light => gpui::rgb(0x7e22ce).into(),
                    0x82aaff if light => gpui::rgb(0x1d4ed8).into(),
                    other => gpui::rgb(other).into(),
                };
                text = text.child(div().text_color(seg_color).child(seg));
            }
            let mut r = div()
                .relative()
                .h(px(LINE_H))
                .flex()
                .child(
                    div()
                        .w(px(GUTTER))
                        .flex_none()
                        .pr_2()
                        .text_right()
                        .text_color(c.muted_foreground)
                        .child(format!("{}", row + 1)),
                )
                .child(text);
            if row == crow && self.script_focused {
                r = r.child(
                    div()
                        .absolute()
                        .top(px(1.0))
                        .left(px(GUTTER + ccol as f32 * CHAR_W))
                        .w(px(1.5))
                        .h(px(LINE_H - 2.0))
                        .bg(c.foreground),
                );
            }
            code = code.child(r);
        }
        let editor = div()
            .id("script-editor")
            .relative()
            .flex_1()
            .min_h(px(120.0))
            .overflow_hidden()
            .rounded_md()
            .bg(c.background)
            .border_1()
            .border_color(if self.script_focused { c.ring } else { c.border })
            .font_family(theme.fonts.mono.clone())
            .text_size(px(12.0))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.script_click(ev.position);
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                this.script_scroll_by(f32::from(ev.delta.pixel_delta(px(LINE_H)).y));
                cx.notify();
            }))
            .child(probe(self.script_bounds.clone()))
            .child(code);

        let mut out = div().flex().flex_col().font_family(theme.fonts.mono.clone()).text_size(px(11.0));
        for (l, err) in &self.script_out {
            out = out.child(
                div()
                    .text_color(if *err { c.destructive } else { c.muted_foreground })
                    .child(l.clone()),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).child("Script"))
                            .child(Badge::new("Rhai").variant(BadgeVariant::Secondary)),
                    )
                    .child(
                        Button::new("panel-run")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Default)
                            .child(lucide(LucideIcon::Play).size(px(11.)))
                            .label("Run ⌘↵")
                            .on_click(self.click(cx, |s| s.run_script())),
                    ),
            )
            .child(div().text_xs().text_color(c.muted_foreground).child("rect, cuboid, extrude, key, appear … click editor to type"))
            .child(editor)
            .child(Separator::new("script-out-sep"))
            .child(heading("Output", cx))
            .child(
                div()
                    .h(px(140.0))
                    .flex_none()
                    .rounded_md()
                    .border_1()
                    .border_color(c.border)
                    .bg(c.background)
                    .p_1p5()
                    .child(ScrollArea::new("script-out-scroll").size_full().child(out)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Value {
        json!({ "width": 600, "height": 400, "objects": [], "timeline": [] })
    }

    #[test]
    fn a_script_builds_objects_and_keys() {
        let src = "cuboid(\"a\", 10, 20, 30); fill(\"a\", \"rose\"); key(\"a\", \"pos\", 1.5, [10, 0, 0]); appear(\"a\", 0, \"create\");";
        let o = run(&base(), src).unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(o.doc["objects"][0]["fill"], "rose");
        assert_eq!(o.doc["objects"][0]["size"], json!([10, 20, 30]));
        assert_eq!(o.doc["studio"]["keys"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn running_twice_gives_the_same_scene() {
        let src = "rect(\"r\", 40, 40); extrude(\"r\", 30); key(\"r\", \"opacity\", 1, 0.5);";
        let once = run(&base(), src).unwrap().doc;
        let twice = run(&once, src).unwrap().doc;
        assert_eq!(once["objects"], twice["objects"]);
        assert_eq!(once["studio"], twice["studio"]);
    }

    #[test]
    fn loops_math_and_print_work() {
        let src = "for i in 0..4 { cube(\"c\" + i, 10 + i); at(\"c\" + i, cos(i * 1.0) * 50, 0, 0); } print(\"done\");";
        let o = run(&base(), src).unwrap();
        assert_eq!(o.doc["objects"].as_array().unwrap().len(), 4);
        assert_eq!(o.output, vec!["done".to_string()]);
    }

    #[test]
    fn mistakes_are_reported_with_a_position_not_a_crash() {
        let e = run(&base(), "fill(\"nope\", \"red\");").err().unwrap();
        assert!(e.message.contains("nope"), "{}", e.message);
        let e = run(&base(), "let x = ;").err().unwrap();
        assert!(!e.message.is_empty());
        // An endless loop is stopped rather than freezing the window.
        assert!(run(&base(), "loop { }").is_err());
    }

    #[test]
    fn the_examples_all_run_and_build() {
        use rough_animations::spec::Spec;
        for (name, src) in EXAMPLES {
            let o = run(&base(), src).unwrap_or_else(|e| panic!("{name}: {}", e.message));
            let spec = Spec::parse(&crate::keyframes::for_engine(&o.doc).to_string()).unwrap_or_else(|e| panic!("{name}: {e}"));
            spec.build().unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn highlighting_keeps_every_character() {
        for line in ["let x = 10; // note", "    cuboid(\"a\", 1.5, -2);", "if a { \"s\" }"] {
            let joined: String = highlight(line).into_iter().map(|(s, _)| s).collect();
            assert_eq!(joined, line);
        }
    }
}
