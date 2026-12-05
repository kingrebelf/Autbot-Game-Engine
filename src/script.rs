//! Rhai scripting. Agents write gameplay as plain-text scripts attached to
//! entities (`fn update(dt)` runs every frame, `ID` is the entity id) or as
//! named global scripts. Scripts talk to the world through the functions below.

use crate::procgen::{self, BodyData, Stamp};
use crate::scene::Entity;
use crate::universe::Site;
use std::sync::Arc;
use rhai::{Array, Dynamic, Engine as Rhai, Scope, AST};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Default)]
pub struct ScriptCtx {
    pub entities: Vec<Entity>,
    pub player_pos: [f32; 3],
    pub time: f64,
    /// the body the player is on: surface data, local site frame, terrain edits
    pub world: Option<(Arc<BodyData>, Site, Arc<Vec<Stamp>>)>,
    /// true while the player is on the home planet (entities spawned there need no body name)
    pub home_body: bool,
    pub commands: Vec<String>,
    pub logs: Vec<String>,
    pub next_id: u32,
    pub despawned: Vec<u32>,
    pub rng: u64,
}

impl ScriptCtx {
    fn find(&self, id: i64) -> Option<usize> {
        self.entities.iter().position(|e| e.id as i64 == id)
    }
}

pub struct Scripts {
    pub rhai: Rhai,
    pub ctx: Rc<RefCell<ScriptCtx>>,
    cache: HashMap<String, (String, Option<AST>)>,
    pub globals: Vec<(String, String)>,
    errors: HashMap<String, String>,
}

fn arr3(v: [f32; 3]) -> Array {
    vec![Dynamic::from_float(v[0] as f64), Dynamic::from_float(v[1] as f64), Dynamic::from_float(v[2] as f64)]
}

fn json_to_dyn(v: &serde_json::Value) -> Dynamic {
    match v {
        serde_json::Value::Bool(b) => Dynamic::from_bool(*b),
        serde_json::Value::Number(n) => n.as_i64().map(Dynamic::from_int).unwrap_or_else(|| Dynamic::from_float(n.as_f64().unwrap_or(0.0))),
        serde_json::Value::String(s) => Dynamic::from(s.clone()),
        serde_json::Value::Array(a) => Dynamic::from_array(a.iter().map(json_to_dyn).collect()),
        _ => Dynamic::UNIT,
    }
}

fn dyn_to_json(d: &Dynamic) -> serde_json::Value {
    if let Ok(b) = d.as_bool() {
        return b.into();
    }
    if let Ok(i) = d.as_int() {
        return i.into();
    }
    if let Ok(f) = d.as_float() {
        return f.into();
    }
    if d.is_string() {
        return d.clone().into_string().unwrap_or_default().into();
    }
    if d.is_array() {
        let a = d.clone().into_array().unwrap_or_default();
        return serde_json::Value::Array(a.iter().map(dyn_to_json).collect());
    }
    serde_json::Value::Null
}

impl Scripts {
    pub fn new() -> Self {
        let ctx = Rc::new(RefCell::new(ScriptCtx { rng: 0x1234_5678, ..Default::default() }));
        let mut r = Rhai::new();
        r.set_max_operations(2_000_000);
        r.set_max_call_levels(64);

        let c = ctx.clone();
        r.register_fn("get_pos", move |id: i64| -> Array {
            let c = c.borrow();
            c.find(id).map(|i| arr3(c.entities[i].position)).unwrap_or_default()
        });
        let c = ctx.clone();
        r.register_fn("set_pos", move |id: i64, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].position = [x as f32, y as f32, z as f32];
            }
        });
        let c = ctx.clone();
        r.register_fn("move_by", move |id: i64, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let p = &mut c.entities[i].position;
                p[0] += x as f32;
                p[1] += y as f32;
                p[2] += z as f32;
            }
        });
        let c = ctx.clone();
        r.register_fn("get_rot", move |id: i64| -> Array {
            let c = c.borrow();
            c.find(id).map(|i| arr3(c.entities[i].rotation)).unwrap_or_default()
        });
        let c = ctx.clone();
        r.register_fn("set_rot", move |id: i64, yaw: f64, pitch: f64, roll: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].rotation = [yaw as f32, pitch as f32, roll as f32];
            }
        });
        let c = ctx.clone();
        r.register_fn("set_scale", move |id: i64, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].scale = [x as f32, y as f32, z as f32];
            }
        });
        let c = ctx.clone();
        r.register_fn("set_color", move |id: i64, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].color = [x as f32, y as f32, z as f32];
            }
        });
        let c = ctx.clone();
        r.register_fn("player_pos", move || -> Array { arr3(c.borrow().player_pos) });
        let c = ctx.clone();
        r.register_fn("distance_to_player", move |id: i64| -> f64 {
            let c = c.borrow();
            c.find(id)
                .map(|i| {
                    let p = c.entities[i].position;
                    let q = c.player_pos;
                    (((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)) as f64).sqrt()
                })
                .unwrap_or(-1.0)
        });
        let c = ctx.clone();
        r.register_fn("terrain_height", move |x: f64, z: f64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => body.height_dir(site.dir(x, z), stamps) as f64,
                None => 0.0,
            }
        });
        // ---- procedural generation helpers (site-local x, z on the body the player is on)
        let c = ctx.clone();
        r.register_fn("noise", move |x: f64, z: f64, wavelength: f64, octaves: i64, seed: i64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((_, site, _)) => {
                    let (k, n) = procgen::wavelength_to_kn(wavelength as f32);
                    procgen::fbm3(procgen::WPos::from_d(site.dir(x, z) * site.radius), k, n, octaves.clamp(1, 12) as u32, seed as u32) as f64
                }
                None => 0.0,
            }
        });
        let c = ctx.clone();
        r.register_fn("slope_deg", move |x: f64, z: f64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let dir = site.dir(x, z);
                    (body.normal_dir(dir, stamps, 1.0).dot(dir.as_vec3()).clamp(-1.0, 1.0).acos() as f64).to_degrees()
                }
                None => 0.0,
            }
        });
        let c = ctx.clone();
        r.register_fn("forest_density", move |x: f64, z: f64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let dir = site.dir(x, z);
                    let up = dir.as_vec3();
                    let h = body.height_dir(dir, stamps);
                    body.forest_density(procgen::WPos::from_d(dir * body.radius), up, h, 1.0 - body.normal_dir(dir, stamps, 1.0).dot(up)) as f64
                }
                None => 0.0,
            }
        });
        let c = ctx.clone();
        r.register_fn("biome", move |x: f64, z: f64| -> String {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let dir = site.dir(x, z);
                    let up = dir.as_vec3();
                    let h = body.height_dir(dir, stamps);
                    body.biome_name(procgen::WPos::from_d(dir * body.radius), up, h, 1.0 - body.normal_dir(dir, stamps, 1.0).dot(up)).to_string()
                }
                None => String::new(),
            }
        });
        let c = ctx.clone();
        r.register_fn("is_water", move |x: f64, z: f64| -> bool {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => body.has_water && body.height_dir(site.dir(x, z), stamps) < body.sea_level,
                None => false,
            }
        });
        let c = ctx.clone();
        r.register_fn("scatter", move |mesh: &str, count: i64, x: f64, z: f64, radius: f64, seed: i64| -> Array {
            let mut c = c.borrow_mut();
            let Some((body, site, stamps)) = c.world.clone() else { return Array::new() };
            let pts = procgen::scatter(&body, &stamps, site.dir(x, z), radius, count.clamp(0, 2000) as usize, &procgen::ScatterRule::default(), seed as u64);
            let home = c.home_body;
            let mut ids = Array::new();
            for q in pts {
                let l = site.to_local(q.dir * site.radius);
                c.next_id += 1;
                let id = c.next_id;
                c.entities.push(Entity {
                    id,
                    name: format!("{mesh}_{id}"),
                    mesh: mesh.to_string(),
                    position: [l.x as f32, 0.0, l.z as f32],
                    rotation: [q.yaw_deg, 0.0, 0.0],
                    snap_to_ground: true,
                    body: if home { String::new() } else { body.name.clone() },
                    ..Default::default()
                });
                ids.push(Dynamic::from_int(id as i64));
            }
            ids
        });
        let c = ctx.clone();
        r.register_fn("time", move || -> f64 { c.borrow().time });
        let c = ctx.clone();
        r.register_fn("rand", move || -> f64 {
            let mut c = c.borrow_mut();
            c.rng ^= c.rng << 13;
            c.rng ^= c.rng >> 7;
            c.rng ^= c.rng << 17;
            (c.rng >> 11) as f64 / (1u64 << 53) as f64
        });
        let c = ctx.clone();
        r.register_fn("log", move |s: &str| c.borrow_mut().logs.push(s.to_string()));
        let c = ctx.clone();
        r.register_fn("cmd", move |s: &str| c.borrow_mut().commands.push(s.to_string()));
        let c = ctx.clone();
        r.register_fn("spawn", move |mesh: &str, x: f64, y: f64, z: f64| -> i64 {
            let mut c = c.borrow_mut();
            c.next_id += 1;
            let id = c.next_id;
            let body = match (&c.world, c.home_body) {
                (Some((b, _, _)), false) => b.name.clone(),
                _ => String::new(),
            };
            c.entities.push(Entity { id, name: format!("{mesh}_{id}"), mesh: mesh.to_string(), position: [x as f32, y as f32, z as f32], body, ..Default::default() });
            id as i64
        });
        let c = ctx.clone();
        r.register_fn("despawn", move |id: i64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities.remove(i);
                c.despawned.push(id as u32);
            }
        });
        let c = ctx.clone();
        r.register_fn("find", move |name: &str| -> i64 { c.borrow().entities.iter().find(|e| e.name == name).map(|e| e.id as i64).unwrap_or(-1) });
        let c = ctx.clone();
        r.register_fn("tagged", move |tag: &str| -> Array {
            c.borrow().entities.iter().filter(|e| e.tags.iter().any(|t| t == tag)).map(|e| Dynamic::from_int(e.id as i64)).collect()
        });
        let c = ctx.clone();
        r.register_fn("get_data", move |id: i64, key: &str| -> Dynamic {
            let c = c.borrow();
            c.find(id).and_then(|i| c.entities[i].data.get(key).map(json_to_dyn)).unwrap_or(Dynamic::UNIT)
        });
        let c = ctx.clone();
        r.register_fn("set_data", move |id: i64, key: &str, v: Dynamic| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let e = &mut c.entities[i];
                if !e.data.is_object() {
                    e.data = serde_json::json!({});
                }
                e.data[key] = dyn_to_json(&v);
            }
        });

        Scripts { rhai: r, ctx, cache: HashMap::new(), globals: vec![], errors: HashMap::new() }
    }

    fn compile(&mut self, key: &str, src: &str) -> Option<AST> {
        if let Some((s, ast)) = self.cache.get(key) {
            if s == src {
                return ast.clone();
            }
        }
        let ast = match self.rhai.compile(src) {
            Ok(a) => Some(a),
            Err(e) => {
                let msg = format!("script '{key}' compile error: {e}");
                self.ctx.borrow_mut().logs.push(msg.clone());
                self.errors.insert(key.to_string(), msg);
                None
            }
        };
        self.cache.insert(key.to_string(), (src.to_string(), ast.clone()));
        ast
    }

    fn call(&mut self, key: &str, ast: &AST, func: &str, id: i64, dt: f64) {
        if !ast.iter_functions().any(|f| f.name == func) {
            return;
        }
        let mut scope = Scope::new();
        scope.push_constant("ID", id);
        let res = if func == "update" { self.rhai.call_fn::<Dynamic>(&mut scope, ast, func, (dt,)) } else { self.rhai.call_fn::<Dynamic>(&mut scope, ast, func, ()) };
        if let Err(e) = res {
            let msg = format!("script '{key}' {func} error: {e}");
            if self.errors.get(key) != Some(&msg) {
                self.ctx.borrow_mut().logs.push(msg.clone());
                self.errors.insert(key.to_string(), msg);
            }
        }
    }

    /// Run `update(dt)` on every scripted entity and global script.
    pub fn update(&mut self, dt: f64, inited: &mut std::collections::HashSet<String>) {
        let jobs: Vec<(String, String, i64)> = {
            let c = self.ctx.borrow();
            c.entities.iter().filter(|e| !e.script.is_empty()).map(|e| (format!("entity:{}", e.id), e.script.clone(), e.id as i64)).collect()
        };
        let globals = self.globals.clone();
        for (key, src, id) in jobs.into_iter().chain(globals.into_iter().map(|(n, s)| (format!("global:{n}"), s, -1))) {
            if let Some(ast) = self.compile(&key, &src) {
                if !inited.contains(&key) {
                    inited.insert(key.clone());
                    self.call(&key, &ast, "init", id, 0.0);
                }
                self.call(&key, &ast, "update", id, dt);
            }
        }
    }

    pub fn eval(&mut self, src: &str) -> Result<String, String> {
        let mut scope = Scope::new();
        scope.push_constant("ID", -1i64);
        self.rhai.eval_with_scope::<Dynamic>(&mut scope, src).map(|d| dyn_to_json(&d).to_string()).map_err(|e| e.to_string())
    }
}
