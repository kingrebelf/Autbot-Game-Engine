//! Meshes of the building kit made while playing. Every part of a town carries its recipe (`data.kit`), so its mesh
//! is only needed on the graphics card while the part is near: it is made on other cores when the part first comes
//! into view, and handed over a frame or a few later. A city's far districts cost no video memory this way.

use crate::engine::Engine;
use crate::treegen::Mesh;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// Most meshes asked for and not here yet.
const MOST_WAITING: usize = 512;

type Done = Arc<Mutex<Vec<(String, Option<Mesh>)>>>;

#[derive(Default)]
pub struct TownMeshes {
    done: Done,
    waiting: HashSet<String>,
    /// recipes that give nothing, and meshes the graphics card had no room for: not asked for again every frame
    refused: HashSet<String>,
}

impl TownMeshes {
    /// Whether asking for this mesh now would start anything.
    pub fn wants(&self, name: &str) -> bool {
        self.waiting.len() < MOST_WAITING && !self.waiting.contains(name) && !self.refused.contains(name)
    }

    /// Meshes being made.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Start making a mesh from the recipe in an entity's data.
    pub fn ask(&mut self, name: &str, data: &Value) {
        self.waiting.insert(name.to_string());
        let (name, data, done) = (name.to_string(), data.clone(), self.done.clone());
        // (not rayon's shared pool: a dozen buildings coming into view would take every core from the frame)
        crate::engine::side_pool().spawn(move || {
            let m = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::architect::kit::from_data(&data))).unwrap_or(None);
            done.lock().unwrap_or_else(|e| e.into_inner()).push((name, m));
        });
    }

    /// Room was made on the graphics card: what it refused may be asked for again.
    pub fn forgive(&mut self) {
        self.refused.clear();
    }
}

/// Hand the meshes that are ready to the renderer.
pub fn collect(e: &mut Engine) {
    if e.town_meshes.waiting.is_empty() {
        return;
    }
    let done = std::mem::take(&mut *e.town_meshes.done.lock().unwrap_or_else(|e| e.into_inner()));
    if done.is_empty() {
        return;
    }
    let mut ready = vec![];
    for (name, m) in done {
        e.town_meshes.waiting.remove(&name);
        match m.filter(|m| !m.indices.is_empty()) {
            Some(m) => ready.push((name, m)),
            None => {
                e.town_meshes.refused.insert(name);
            }
        }
    }
    e.add_town_meshes(&ready);
}

impl Engine {
    /// Hand kit meshes to the renderer. Before its buffers would have to grow, the meshes nobody near uses any more
    /// give their place back.
    pub(crate) fn add_town_meshes(&mut self, list: &[(String, Mesh)]) {
        if !self.renderer.has_mesh_room(list) {
            self.gc_generated_meshes();
        }
        self.renderer.add_entity_meshes(list);
        for (n, m) in list {
            if !m.indices.is_empty() && !self.renderer.ent_meshes.contains_key(n) {
                self.town_meshes.refused.insert(n.clone());
            }
        }
    }

    /// Of the meshes made for a build, those something near the camera uses. (The rest of a big town went straight
    /// to the world store and is made when the player comes near.)
    pub(crate) fn add_meshes_in_use(&mut self, mut list: Vec<(String, Mesh)>) {
        {
            let ctx = self.scripts.ctx.borrow();
            let used: HashSet<&str> = ctx.entities.iter().map(|e| e.mesh.as_str()).filter(|m| m.starts_with("arch:")).collect();
            list.retain(|(n, _)| used.contains(n.as_str()));
        }
        self.add_town_meshes(&list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recipe that gives nothing is tried once, not every frame, until something changes.
    #[test]
    fn a_bad_recipe_is_not_asked_for_again() {
        let mut t = TownMeshes::default();
        assert!(t.wants("arch:x"));
        t.ask("arch:x", &serde_json::json!({}));
        assert!(!t.wants("arch:x"));
        t.waiting.remove("arch:x");
        t.refused.insert("arch:x".into());
        assert!(!t.wants("arch:x"));
        t.forgive();
        assert!(t.wants("arch:x"));
    }
}
