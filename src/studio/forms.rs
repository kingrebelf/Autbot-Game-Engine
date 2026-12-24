//! Forms made from the tool registry, so that every engine tool can be used from the Studio without knowing its
//! JSON, and the search behind "Find anything" (Ctrl+K). The form keeps what the person typed; `collect` turns it
//! into checked parameters. Drawing is here too, since a form is nothing but its fields.

use super::chrome;
use crate::tools::{Param, Tool, Ty};
use egui::Ui;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// A tool's form: values of the simple fields, and the text of the JSON ones. A field not touched is left out.
#[derive(Clone, Debug, Default)]
pub struct Form {
    pub tool: String,
    pub vals: Map<String, Value>,
    pub texts: BTreeMap<String, String>,
    /// The last run: the result or the error, as text.
    pub result: Option<Result<String, String>>,
}

impl Form {
    pub fn new(tool: &str) -> Form {
        Form { tool: tool.into(), ..Default::default() }
    }

    /// The parameters, checked by the tool itself.
    pub fn collect(&self, t: &Tool) -> Result<Map<String, Value>, String> {
        let mut m = self.vals.clone();
        for (k, s) in self.texts.iter().filter(|(_, s)| !s.trim().is_empty()) {
            let any = t.params.iter().any(|p| p.name == k && p.ty == Ty::Any);
            let v = match serde_json::from_str::<Value>(s) {
                Ok(v) => v,
                // a parameter of any type may be a plain word
                Err(_) if any && !s.trim_start().starts_with(['{', '[']) => json!(s.trim()),
                Err(e) => return Err(format!("'{k}' is not valid JSON: {e}")),
            };
            m.insert(k.clone(), v);
        }
        t.validate(&Value::Object(m.clone()))?;
        Ok(m)
    }
}

fn first_value(p: &Param) -> Value {
    let lo = if p.min.is_finite() { p.min } else { 0.0 };
    match p.ty {
        Ty::Num => json!(lo.max(0.0).min(if p.max.is_finite() { p.max } else { f64::MAX })),
        Ty::Int => json!(lo.max(0.0) as i64),
        Ty::Bool => json!(true),
        Ty::Vec(n) => json!(vec![0.0; n]),
        Ty::Str => json!(p.choices.first().copied().unwrap_or("")),
        _ => Value::Null,
    }
}

/// Draw the fields. Returns true when Enter was pressed in one of them.
pub fn draw(ui: &mut Ui, form: &mut Form, t: &Tool, eye: [f64; 3], sel: &[u32]) -> bool {
    let mut enter = false;
    let mut list: Vec<&Param> = t.params.iter().collect();
    list.sort_by_key(|p| !p.required);
    for p in list {
        let json_field = matches!(p.ty, Ty::Arr | Ty::Obj | Ty::Any);
        let set = if json_field { form.texts.get(p.name).is_some_and(|s| !s.trim().is_empty()) } else { form.vals.contains_key(p.name) };
        ui.horizontal(|ui| {
            let col = if set { chrome::TEXT } else { chrome::DIM };
            let name = if p.required { format!("{} *", p.name) } else { p.name.to_string() };
            chrome::label(ui, &name, 130.0, col).on_hover_text(p.doc);
            let k = p.name.to_string();
            let mut keep = |r: &egui::Response, ui: &Ui| enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            match p.ty {
                Ty::Str if p.choices.is_empty() => {
                    let mut s = form.vals.get(&k).and_then(Value::as_str).unwrap_or("").to_string();
                    let r = ui.add(egui::TextEdit::singleline(&mut s).desired_width(230.0));
                    if r.changed() {
                        if s.is_empty() { form.vals.remove(&k); } else { form.vals.insert(k, json!(s)); }
                    }
                    keep(&r, ui);
                }
                Ty::Str => {
                    let cur = form.vals.get(&k).and_then(Value::as_str).unwrap_or("").to_string();
                    egui::ComboBox::from_id_salt(("tool_form", p.name)).selected_text(if cur.is_empty() { "default".into() } else { cur.clone() }).width(230.0).show_ui(ui, |ui| {
                        if ui.selectable_label(cur.is_empty(), "default").clicked() {
                            form.vals.remove(&k);
                        }
                        for c in p.choices {
                            if ui.selectable_label(cur == *c, *c).clicked() {
                                form.vals.insert(k.clone(), json!(c));
                            }
                        }
                    });
                }
                Ty::Bool => {
                    let cur = form.vals.get(&k).and_then(Value::as_bool);
                    for (v, l) in [(None, "default"), (Some(true), "yes"), (Some(false), "no")] {
                        if ui.selectable_label(cur == v, l).clicked() {
                            match v {
                                None => form.vals.remove(&k),
                                Some(b) => form.vals.insert(k.clone(), json!(b)),
                            };
                        }
                    }
                }
                Ty::Num | Ty::Int | Ty::Vec(_) => {
                    if !set {
                        if ui.button("default").on_hover_text("Click to set a value").clicked() {
                            form.vals.insert(k, first_value(p));
                        }
                    } else if let Ty::Vec(n) = p.ty {
                        let mut a: Vec<f64> = form.vals[&k].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
                        a.resize(n, 0.0);
                        for x in a.iter_mut() {
                            ui.add(egui::DragValue::new(x).speed(0.1).max_decimals(3));
                        }
                        form.vals.insert(k, json!(a));
                    } else {
                        let int = p.ty == Ty::Int;
                        let mut x = form.vals[&k].as_f64().unwrap_or(0.0);
                        let (lo, hi) = (p.min.max(-crate::tools::MAX_MAGNITUDE), p.max.min(crate::tools::MAX_MAGNITUDE));
                        let span = if (hi - lo) < 1.0e6 { (hi - lo) / 400.0 } else { 0.25 };
                        let r = ui.add(egui::DragValue::new(&mut x).speed(if int { span.clamp(0.05, 50.0) } else { span.clamp(0.002, 5.0) }).range(lo..=hi).max_decimals(if int { 0 } else { 4 }));
                        if r.changed() {
                            form.vals.insert(k, if int { json!(x.round() as i64) } else { json!(x) });
                        }
                        keep(&r, ui);
                    }
                }
                Ty::Arr | Ty::Obj | Ty::Any => {
                    let s = form.texts.entry(k).or_default();
                    let hint = match p.ty { Ty::Arr => "[ ... ]", Ty::Obj => "{ ... }", _ => "value or JSON" };
                    ui.add(egui::TextEdit::multiline(s).code_editor().desired_rows(1).desired_width(230.0).hint_text(hint));
                }
            }
            // shortcuts for what a person would otherwise look up
            let near = [(eye[0] * 100.0).round() / 100.0, (eye[1] * 100.0).round() / 100.0, (eye[2] * 100.0).round() / 100.0];
            match (p.name, p.ty) {
                ("x", Ty::Num) | ("z", Ty::Num) if !set => {
                    if ui.small_button("view").on_hover_text("Where the view looks").clicked() {
                        form.vals.insert("x".into(), json!(near[0]));
                        form.vals.insert("z".into(), json!(near[2]));
                    }
                }
                ("position", Ty::Vec(3) | Ty::Any) if !set => {
                    if ui.small_button("view").on_hover_text("Where the view looks").clicked() {
                        if p.ty == Ty::Any { form.texts.insert("position".into(), format!("[{}, {}, {}]", near[0], near[1], near[2])); } else { form.vals.insert("position".into(), json!(near)); }
                    }
                }
                ("id", Ty::Int) if !set && !sel.is_empty() => {
                    if ui.small_button("selected").clicked() {
                        form.vals.insert("id".into(), json!(sel[0]));
                    }
                }
                ("ids", Ty::Arr) if !set && !sel.is_empty() => {
                    if ui.small_button("selected").clicked() {
                        form.texts.insert("ids".into(), json!(sel).to_string());
                    }
                }
                _ => {}
            }
            if set && ui.small_button("×").on_hover_text("Back to the default").clicked() {
                form.vals.remove(p.name);
                form.texts.remove(p.name);
            }
        });
    }
    enter
}

/// How well `text` matches what was typed: every word must appear (in order of letters at worst); higher is better.
/// Words found at the start of a word score most, letters merely in order least.
pub fn score(query: &str, title: &str, more: &str) -> Option<i32> {
    let (t, m) = (title.to_lowercase(), more.to_lowercase());
    let mut total = 0;
    for w in query.to_lowercase().split_whitespace() {
        let word_start = |s: &str| s.match_indices(w).any(|(i, _)| i == 0 || !s.as_bytes()[i - 1].is_ascii_alphanumeric());
        total += if t == w {
            120
        } else if t.starts_with(w) {
            90
        } else if word_start(&t) {
            70
        } else if t.contains(w) {
            45
        } else if word_start(&m) {
            25
        } else if m.contains(w) {
            10
        } else if w.len() >= 3 && in_order(w, &t) {
            4
        } else {
            return None;
        };
    }
    // of two equal matches the shorter name is meant
    Some(total * 100 - title.len().min(99) as i32)
}

fn in_order(needle: &str, hay: &str) -> bool {
    let mut it = hay.chars();
    needle.chars().all(|c| it.any(|h| h == c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ranks_what_was_meant_first() {
        let mut hits: Vec<(i32, &str)> = crate::tools::registry().iter().filter_map(|t| score("spawn vehicle", &t.name.replace('_', " "), t.doc).map(|s| (s, t.name))).collect();
        hits.sort_by_key(|h| -h.0);
        assert_eq!(hits[0].1, "vehicle_spawn", "{:?}", &hits[..3]);
        assert!(score("zzqx", "Save scene", "").is_none());
        assert!(score("save", "Save scene", "") > score("save", "Autosave", ""));
        assert!(score("svscn", "save scene", "").is_some(), "letters in order");
    }

    #[test]
    fn forms_collect_and_check() {
        let t = crate::tools::find("spawn_entity").unwrap();
        let mut f = Form::new("spawn_entity");
        f.vals.insert("mesh".into(), json!("cube"));
        f.vals.insert("position".into(), json!([1.0, 2.0, 3.0]));
        f.texts.insert("data".into(), "{\"a\": 1}".into());
        assert_eq!(f.collect(t).unwrap()["data"]["a"], 1);
        f.texts.insert("data".into(), "{oops".into());
        assert!(f.collect(t).unwrap_err().contains("not valid JSON"));
    }

    /// The form's first value for a field is one the tool accepts, for every tool in the engine.
    #[test]
    fn first_values_are_in_range() {
        for t in crate::tools::registry() {
            for p in t.params.iter().filter(|p| matches!(p.ty, Ty::Num | Ty::Int | Ty::Bool | Ty::Vec(_)) || !p.choices.is_empty()) {
                p.check(&first_value(p)).unwrap_or_else(|e| panic!("{}.{}: {e}", t.name, p.name));
            }
        }
    }
}
