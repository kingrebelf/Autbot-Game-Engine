//! A picture of the whole world that can be written to a file away from the engine thread.
//!
//! Taking it is cheap: the live entities are copied, and the world store's cells are shared as the JSON lines
//! they already are. Turning it into text (`text`) needs nothing from the engine, so an autosave does that, and
//! the writing, on a thread of its own. In a big world the stored lines go into the file as they are, without
//! being read into entities and written out again.

use crate::engine::Engine;
use crate::scene::Entity;
use serde_json::Value;
use std::sync::Arc;

/// Files with more entities than this are written compactly (nobody reads them, and they are half the size).
pub const PRETTY_ENTITIES: usize = 5000;

/// Stands in the scene where the entities go. (Written as JSON it holds escapes that no name typed by a person has.)
const MARK: &str = "\u{1}entities\u{1}";

/// One stored cell's entities.
pub enum Part {
    Lines(Arc<Vec<u8>>),
    List(Arc<Vec<Entity>>),
}

pub struct Snapshot {
    /// The document, with the scene's entities still missing.
    doc: Value,
    live: Vec<Entity>,
    stored: Vec<Part>,
    pub entities: usize,
}

impl Snapshot {
    /// The world now, as the scene in the document `wrap` makes from it. Fails when a stored cell cannot be read.
    pub fn take(e: &Engine, wrap: impl FnOnce(Value) -> Value) -> Result<Snapshot, String> {
        let live = super::live_scene_entities(e);
        let (stored, n) = e.world.store.parts().map_err(super::unreadable)?;
        let doc = wrap(e.scene_with(Value::String(MARK.into())));
        Ok(Snapshot { doc, entities: live.len() + n, live, stored })
    }

    /// The document without its entities (`scene.entities` is a placeholder).
    pub fn doc(&self) -> &Value {
        &self.doc
    }

    /// The file's text: indented for people while it is small, compact when it lists many entities.
    pub fn text(mut self) -> Result<String, String> {
        short(&mut self.doc);
        let pretty = self.entities <= PRETTY_ENTITIES;
        let lines = sorted_lines(&self.live, &self.stored);
        let doc = if pretty { serde_json::to_string_pretty(&self.doc) } else { serde_json::to_string(&self.doc) }.map_err(|e| e.to_string())?;
        let mark = serde_json::to_string(MARK).map_err(|e| e.to_string())?;
        let at = doc.find(&mark).ok_or("the scene has no place for its entities")?;
        // (indented like the line the list starts on)
        let line = doc[..at].rfind('\n').map(|i| &doc[i + 1..at]).unwrap_or("");
        let indent = " ".repeat(line.len() - line.trim_start().len());
        let mut out = String::with_capacity(doc.len() + lines.iter().map(|l| l.1.len() + 1).sum::<usize>() * if pretty { 2 } else { 1 });
        out.push_str(&doc[..at]);
        out.push('[');
        for (i, (_, l)) in lines.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let l = std::str::from_utf8(l).map_err(|e| e.to_string())?;
            if pretty {
                let v: Value = serde_json::from_str(l).map_err(|e| e.to_string())?;
                for t in serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?.lines() {
                    out.push('\n');
                    out.push_str(&indent);
                    out.push_str("  ");
                    out.push_str(t);
                }
            } else {
                out.push_str(l);
            }
        }
        if pretty && !lines.is_empty() {
            out.push('\n');
            out.push_str(&indent);
        }
        out.push(']');
        out.push_str(&doc[at + mark.len()..]);
        Ok(out)
    }
}

/// Write numbers the way they were meant. A single-precision 8.69 becomes 8.6899995803833 on its way into a JSON
/// value; as 8.69 it reads back as the very same single, and big worlds take half the space on disk.
pub fn short(v: &mut Value) {
    match v {
        Value::Number(n) => {
            let Some(x) = n.as_f64().filter(|x| n.is_f64() && x.fract() != 0.0) else { return };
            let s = x as f32;
            if s as f64 == x && let Some(m) = s.to_string().parse().ok().and_then(serde_json::Number::from_f64) {
                *n = m;
            }
        }
        Value::Array(l) => l.iter_mut().for_each(short),
        Value::Object(m) => m.values_mut().for_each(short),
        _ => {}
    }
}

/// Every entity as one line of JSON, by id.
fn sorted_lines<'a>(live: &[Entity], stored: &'a [Part]) -> Vec<(u32, std::borrow::Cow<'a, [u8]>)> {
    use std::borrow::Cow;
    let mut out: Vec<(u32, Cow<[u8]>)> = vec![];
    let own = |list: &[Entity], out: &mut Vec<(u32, Cow<[u8]>)>| {
        for e in list {
            match serde_json::to_vec(e) {
                Ok(b) => out.push((e.id, Cow::Owned(b))),
                Err(x) => log::error!("save: entity {} cannot be written: {x}", e.id),
            }
        }
    };
    own(live, &mut out);
    for p in stored {
        match p {
            Part::List(v) => own(v, &mut out),
            Part::Lines(b) => {
                for l in b.split(|c| *c == b'\n').filter(|l| !l.is_empty()) {
                    // (one damaged line would make the whole file unreadable)
                    match serde_json::from_slice::<Id>(l) {
                        Ok(id) => out.push((id.id, Cow::Borrowed(l))),
                        Err(x) => log::error!("save: an entity record cannot be read, left out: {x}"),
                    }
                }
            }
        }
    }
    out.sort_by_key(|l| l.0);
    out
}

#[derive(serde::Deserialize)]
struct Id {
    #[serde(default)]
    id: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_are_written_short_and_read_back_the_same() {
        let singles: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.7310521 - 311.0) * 10f32.powi(i % 13 - 6)).collect();
        let mut v = json!({"a": [8.69f32, 0.62f32, 3], "singles": singles, "double": 0.123456789012345, "id": 7u64});
        let long = v.to_string().len();
        short(&mut v);
        assert_eq!(v["a"].to_string(), "[8.69,0.62,3]");
        assert_eq!((v["double"].as_f64(), v["id"].as_u64()), (Some(0.123456789012345), Some(7)));
        let text = v.to_string();
        assert!(text.len() * 10 < long * 7, "{} of {long} bytes", text.len());
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::from_value::<Vec<f32>>(back["singles"].clone()).unwrap(), singles);
        // once short it stays as it is
        let once = v.clone();
        short(&mut v);
        assert_eq!(v, once);
    }

    fn ent(id: u32) -> Entity {
        Entity { id, name: format!("e\"{id}\n"), ..Default::default() }
    }

    fn snap(live: u32, stored: u32) -> Snapshot {
        let lines = Part::Lines(Arc::new(super::super::store::encode(&(1..=stored).map(|i| ent(i * 2)).collect::<Vec<_>>())));
        let live: Vec<Entity> = (0..live).map(|i| ent(i * 2 + 1)).collect();
        let list = Part::List(Arc::new(vec![ent(1_000_000)]));
        Snapshot { doc: json!({"a": 1, "scene": {"day": 2, "entities": MARK, "z": "entities"}}), entities: live.len() + stored as usize + 1, live, stored: vec![lines, list] }
    }

    #[test]
    fn small_and_big_files_hold_every_entity_in_order() {
        for (live, stored) in [(3, 4), (0, 0), (2000, 9000)] {
            let text = snap(live, stored).text().unwrap();
            let v: Value = serde_json::from_str(&text).unwrap();
            let ids: Vec<u64> = v["scene"]["entities"].as_array().unwrap().iter().map(|e| e["id"].as_u64().unwrap()).collect();
            assert_eq!(ids.len(), (live + stored + 1) as usize);
            assert!(ids.is_sorted());
            assert_eq!((v["a"].as_u64(), v["scene"]["day"].as_u64(), v["scene"]["z"].as_str()), (Some(1), Some(2), Some("entities")));
            assert_eq!(text.contains('\n'), live < 1000, "pretty only when small");
            // the same document through serde: the text is what it would have written
            if live < 1000 {
                assert_eq!(text, serde_json::to_string_pretty(&v).unwrap());
            }
        }
    }

    #[test]
    fn a_damaged_line_costs_only_itself() {
        let mut s = snap(1, 6000);
        s.stored.push(Part::Lines(Arc::new(b"{\"id\": 7, \"name\"\n".to_vec())));
        let v: Value = serde_json::from_str(&s.text().unwrap()).unwrap();
        assert_eq!(v["scene"]["entities"].as_array().unwrap().len(), 6002);
    }
}
