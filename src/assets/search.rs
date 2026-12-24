//! Offline semantic search over the asset index: tokens from names, folders and tags, a light
//! stemmer, a concept table of synonyms (and era, condition and region words), BM25 ranking,
//! optional embeddings from an OpenAI-compatible endpoint, and "more like this".

use super::index::{self, words, Asset, Index};
use super::{norm, Config, Store};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------------ words

/// A light English stemmer: enough that refrigerator/refrigerated/refrigerators, shops/shop and
/// weathered/weathering meet.
pub fn stem(w: &str) -> String {
    let w = w.to_lowercase();
    if w.len() <= 3 || w.chars().any(|c| c.is_ascii_digit()) {
        return w;
    }
    let mut s = w.as_str();
    for (suf, rep) in [("ies", "y"), ("sses", "ss"), ("xes", "x"), ("ches", "ch"), ("shes", "sh")] {
        if s.len() > suf.len() + 2
            && let Some(b) = s.strip_suffix(suf)
        {
            return format!("{b}{rep}");
        }
    }
    if s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") && !s.ends_with("is") && s.len() > 3 {
        s = &s[..s.len() - 1];
    }
    for suf in ["ational", "ization", "ation", "ings", "ing", "ers", "er", "ed", "ly", "or"] {
        if s.len() >= suf.len() + 4
            && let Some(b) = s.strip_suffix(suf)
        {
            let b = b.strip_suffix('e').unwrap_or(b);
            // hopping -> hop, but keep "ll", "ss"
            let bytes = b.as_bytes();
            if bytes.len() >= 2 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2] && !matches!(bytes[bytes.len() - 1], b'l' | b's' | b'z') {
                return b[..b.len() - 1].to_string();
            }
            return b.to_string();
        }
    }
    s.strip_suffix('e').filter(|b| b.len() >= 4).unwrap_or(s).to_string()
}

const QUERY_STOP: &[&str] = &["the", "a", "an", "of", "for", "with", "in", "on", "to", "by", "and", "or", "find", "me", "some", "any", "that", "this", "is", "are", "from", "like", "compatible", "appropriate", "matching", "suitable", "assets", "asset", "please", "show", "get", "need", "want"];

/// A concept group: words that mean the same thing for finding assets. `true` marks a style
/// group (era, condition, region, material look) whose words carry over to every clause.
const CONCEPTS: &[(bool, &[&str])] = &[
    // places and buildings
    (false, &["store", "shop", "market", "mart", "minimart", "convenience", "grocery", "supermarket", "retail", "bodega", "kiosk", "deli", "storefront"]),
    (false, &["house", "home", "residence", "dwelling", "cottage", "cabin", "bungalow"]),
    (false, &["building", "structure", "facade", "architecture"]),
    (false, &["gas", "petrol", "fuel", "pump", "filling", "station", "garage"]),
    (false, &["diner", "restaurant", "cafe", "eatery", "kitchen"]),
    (false, &["office", "workplace", "cubicle"]),
    (false, &["warehouse", "depot", "storage", "hangar"]),
    (false, &["interior", "inside", "indoor", "room"]),
    (false, &["exterior", "outside", "outdoor"]),
    // things in shops
    (false, &["fridge", "refrigerator", "refrigerated", "cooler", "freezer", "chiller", "icebox", "cold"]),
    (false, &["display", "shelf", "shelving", "rack", "showcase", "stand", "gondola", "cabinet", "case"]),
    (false, &["counter", "checkout", "register", "till", "cashier"]),
    (false, &["food", "snack", "grocery", "produce", "candy", "chips"]),
    (false, &["drink", "soda", "beverage", "bottle", "can", "cola", "beer"]),
    (false, &["sign", "signage", "billboard", "board", "neon", "poster"]),
    // street and parking
    (false, &["parking", "carpark", "lot", "kerb", "curb", "bollard"]),
    (false, &["road", "street", "asphalt", "pavement", "sidewalk", "highway", "lane"]),
    (false, &["lamp", "light", "streetlight", "lamppost", "lantern"]),
    (false, &["trash", "garbage", "litter", "rubbish", "bin", "dumpster", "waste"]),
    (false, &["fence", "railing", "barrier", "wall"]),
    (false, &["prop", "clutter", "decor", "decoration", "item", "object"]),
    // vehicles
    (false, &["car", "vehicle", "sedan", "auto", "automobile", "coupe", "hatchback", "wagon", "suv", "convertible"]),
    (false, &["truck", "pickup", "lorry", "van", "semi"]),
    (false, &["bus", "coach"]),
    (false, &["bike", "bicycle", "motorbike", "motorcycle", "scooter"]),
    // furniture and props
    (false, &["chair", "seat", "stool", "bench", "armchair", "sofa", "couch"]),
    (false, &["table", "desk"]),
    (false, &["door", "gate", "doorway"]),
    (false, &["window", "glazing", "pane"]),
    (false, &["crate", "box", "container", "chest", "carton"]),
    (false, &["barrel", "drum", "keg", "cask"]),
    (false, &["bed", "mattress", "bunk"]),
    // nature
    (false, &["tree", "oak", "pine", "birch", "palm", "conifer"]),
    (false, &["plant", "foliage", "bush", "shrub", "grass", "vegetation", "flower", "fern"]),
    (false, &["rock", "stone", "boulder", "cliff", "pebble"]),
    // characters
    (false, &["character", "human", "person", "npc", "man", "woman", "people", "civilian", "pedestrian"]),
    (false, &["zombie", "undead", "ghoul", "walker"]),
    (false, &["animal", "creature", "beast"]),
    (false, &["weapon", "gun", "rifle", "pistol", "firearm", "shotgun"]),
    (false, &["rig", "skeleton", "armature", "skinned", "bone"]),
    (false, &["animation", "anim", "clip", "mocap", "motion"]),
    (false, &["walk", "walking", "stroll"]),
    (false, &["run", "running", "sprint", "jog"]),
    (false, &["idle", "stand", "breathing"]),
    // audio
    (false, &["music", "song", "track", "soundtrack", "bgm", "theme", "score"]),
    (false, &["ambient", "ambience", "atmosphere", "background", "loop", "roomtone"]),
    (false, &["footstep", "step", "foley"]),
    (false, &["explosion", "blast", "boom", "detonation"]),
    (false, &["gunshot", "shot", "fire"]),
    (false, &["hum", "buzz", "compressor", "drone"]),
    // textures
    (false, &["texture", "material", "surface", "pbr"]),
    (false, &["albedo", "basecolor", "diffuse", "colour", "color"]),
    (false, &["normal", "normalmap", "nrm"]),
    // style groups: they carry over between clauses
    (true, &["weathered", "worn", "dirty", "grungy", "grunge", "rusty", "rust", "damaged", "abandoned", "derelict", "aged", "distressed", "dilapidated", "ruined", "old", "decayed", "broken"]),
    (true, &["clean", "new", "pristine", "shiny", "polished"]),
    (true, &["american", "usa", "us", "america", "states", "americana"]),
    (true, &["british", "uk", "english", "england", "britain"]),
    (true, &["european", "europe", "euro"]),
    (true, &["japanese", "japan"]),
    (true, &["retro", "vintage", "classic", "antique", "oldschool", "period"]),
    (true, &["1950s", "50s", "fifties", "midcentury"]),
    (true, &["1960s", "60s", "sixties"]),
    (true, &["1970s", "70s", "seventies"]),
    (true, &["1980s", "80s", "eighties"]),
    (true, &["1990s", "90s", "nineties"]),
    (true, &["modern", "contemporary", "current"]),
    (true, &["futuristic", "scifi", "cyberpunk", "future", "space"]),
    (true, &["medieval", "castle", "knight", "fantasy"]),
    (true, &["victorian", "edwardian", "steampunk"]),
    (true, &["industrial", "factory", "metal", "steel"]),
    (true, &["wooden", "wood", "timber", "plank"]),
    (true, &["lowpoly", "low_poly", "stylized", "stylised", "cartoon", "toon"]),
    (true, &["realistic", "photoreal", "scanned", "photogrammetry", "megascan"]),
    (true, &["urban", "city", "downtown"]),
    (true, &["rural", "country", "countryside", "farm", "roadside"]),
];

struct Concepts {
    /// stem -> group ids
    of: HashMap<String, Vec<usize>>,
    groups: Vec<(bool, Vec<String>)>,
}

fn concepts() -> &'static Concepts {
    static C: std::sync::OnceLock<Concepts> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let mut of: HashMap<String, Vec<usize>> = HashMap::new();
        let mut groups = vec![];
        for (i, (style, ws)) in CONCEPTS.iter().enumerate() {
            let stems: Vec<String> = ws.iter().map(|w| stem(w)).collect();
            for s in &stems {
                let e = of.entry(s.clone()).or_default();
                if !e.contains(&i) {
                    e.push(i);
                }
            }
            groups.push((*style, stems));
        }
        Concepts { of, groups }
    })
}

/// Is this (stemmed) word a style word (era, condition, region...)?
fn is_style(s: &str) -> bool {
    concepts().of.get(s).is_some_and(|g| g.iter().any(|&i| concepts().groups[i].0))
}

// ------------------------------------------------------------------ the inverted index

const F_NAME: u8 = 1;
const F_TAGS: u8 = 2;
const F_PATH: u8 = 4;
const F_META: u8 = 8;

struct Posting {
    doc: u32,
    tf: f32,
    fields: u8,
}

pub struct SearchIndex {
    generation: u64,
    postings: HashMap<String, Vec<Posting>>,
    doc_len: Vec<f32>,
    avg_len: f32,
}

fn doc_terms(a: &Asset) -> HashMap<String, (f32, u8)> {
    let mut t: HashMap<String, (f32, u8)> = HashMap::new();
    let mut add = |w: &str, weight: f32, f: u8| {
        let s = stem(w);
        if s.len() < 2 {
            return;
        }
        let e = t.entry(s).or_insert((0.0, 0));
        e.0 += weight;
        e.1 |= f;
    };
    for w in words(&a.name) {
        add(&w, 3.0, F_NAME);
    }
    for w in &a.tags {
        add(w, 1.5, F_TAGS);
    }
    let dirs: Vec<&str> = a.rel.split('/').collect();
    for d in &dirs[..dirs.len().saturating_sub(1)] {
        for w in words(d) {
            add(&w, 0.5, F_PATH);
        }
    }
    add(&a.kind, 1.0, F_META);
    add(&a.format, 0.5, F_META);
    if let Some(m) = &a.mesh {
        if !m.bones.is_empty() {
            for w in ["rigged", "skinned", "skeleton"] {
                add(w, 0.7, F_META);
            }
        }
        for c in &m.clips {
            for w in words(&c.name) {
                add(&w, 1.0, F_META);
            }
        }
        if !m.clips.is_empty() {
            add("animated", 0.7, F_META);
        }
    }
    if let Some(tx) = &a.texture
        && !tx.pbr_role.is_empty()
    {
        add(&tx.pbr_role, 1.0, F_META);
    }
    if let Some(l) = &a.licence {
        for w in words(&l.origin) {
            add(&w, 0.5, F_META);
        }
    }
    t
}

impl SearchIndex {
    pub fn build(idx: &Index) -> SearchIndex {
        let mut postings: HashMap<String, Vec<Posting>> = HashMap::new();
        let mut doc_len = Vec::with_capacity(idx.assets.len());
        for (d, a) in idx.assets.iter().enumerate() {
            let terms = doc_terms(a);
            doc_len.push(terms.values().map(|v| v.0).sum::<f32>());
            for (term, (tf, fields)) in terms {
                postings.entry(term).or_default().push(Posting { doc: d as u32, tf, fields });
            }
        }
        let avg_len = if doc_len.is_empty() { 1.0 } else { doc_len.iter().sum::<f32>() / doc_len.len() as f32 };
        SearchIndex { generation: idx.generation, postings, doc_len, avg_len: avg_len.max(1e-3) }
    }

    fn idf(&self, term: &str) -> f32 {
        let n = self.doc_len.len() as f32;
        let df = self.postings.get(term).map(|p| p.len()).unwrap_or(0) as f32;
        ((n - df + 0.5) / (df + 0.5) + 1.0).ln()
    }
}

static SEARCH_CACHE: Mutex<Option<Arc<SearchIndex>>> = Mutex::new(None);

fn search_index(idx: &Index) -> Arc<SearchIndex> {
    let mut c = SEARCH_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = c.as_ref()
        && s.generation == idx.generation
    {
        return s.clone();
    }
    let s = Arc::new(SearchIndex::build(idx));
    *c = Some(s.clone());
    s
}

// ------------------------------------------------------------------ queries

/// One query word and the terms it stands for.
#[derive(Clone, Debug)]
pub struct QWord {
    pub word: String,
    /// (stem, weight, via_synonym)
    pub terms: Vec<(String, f32, bool)>,
    /// A word carried over from another clause: counts less.
    pub carried: bool,
}

pub fn expand(word: &str, carried: bool) -> QWord {
    let s = stem(word);
    let mut terms = vec![(s.clone(), 1.0, false)];
    if let Some(gs) = concepts().of.get(&s) {
        for &g in gs {
            for m in &concepts().groups[g].1 {
                if !terms.iter().any(|t| &t.0 == m) {
                    terms.push((m.clone(), 0.6, true));
                }
            }
        }
    }
    QWord { word: word.to_string(), terms, carried }
}

pub fn query_words(q: &str) -> Vec<String> {
    words(q).into_iter().filter(|w| !QUERY_STOP.contains(&w.as_str()) && w.len() > 1).collect()
}

/// Split "a, b and c" into clauses (only when that gives two or more).
pub fn clauses(q: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![];
    for p in q.split([',', ';', '\n']) {
        for c in p.split(" and ") {
            let c = c.trim();
            if !query_words(c).is_empty() {
                parts.push(c.to_string());
            }
        }
    }
    if parts.len() < 2 { vec![q.trim().to_string()] } else { parts }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub doc: usize,
    pub score: f32,
    pub why: Vec<String>,
}

/// BM25 over the expanded words, with a bonus for covering more of the query's words.
pub fn rank(si: &SearchIndex, qws: &[QWord]) -> Vec<Hit> {
    const K1: f32 = 1.2;
    const B: f32 = 0.75;
    let mut scores: HashMap<u32, (f32, f32, Vec<String>)> = HashMap::new();
    let total_weight: f32 = qws.iter().map(|q| if q.carried { 0.35 } else { 1.0 }).sum::<f32>().max(1e-3);
    for q in qws {
        let qw = if q.carried { 0.35 } else { 1.0 };
        // best term per document for this word
        let mut best: HashMap<u32, (f32, String)> = HashMap::new();
        for (term, w, syn) in &q.terms {
            let Some(ps) = si.postings.get(term) else { continue };
            let idf = si.idf(term);
            for p in ps {
                let dl = si.doc_len[p.doc as usize];
                let s = idf * (p.tf * (K1 + 1.0)) / (p.tf + K1 * (1.0 - B + B * dl / si.avg_len)) * w * qw;
                if best.get(&p.doc).is_none_or(|b| s > b.0) {
                    let field = if p.fields & F_NAME != 0 { "name" } else if p.fields & F_TAGS != 0 { "tags" } else if p.fields & F_PATH != 0 { "folder" } else { "metadata" };
                    let why = if *syn { format!("'{}' ~ {term} in {field}", q.word) } else { format!("'{}' in {field}", q.word) };
                    best.insert(p.doc, (s, why));
                }
            }
        }
        for (doc, (s, why)) in best {
            let e = scores.entry(doc).or_insert((0.0, 0.0, vec![]));
            e.0 += s;
            e.1 += qw;
            e.2.push(why);
        }
    }
    let mut hits: Vec<Hit> = scores
        .into_iter()
        .map(|(doc, (s, covered, why))| {
            let coverage = covered / total_weight;
            Hit { doc: doc as usize, score: s * (0.4 + 0.6 * coverage), why }
        })
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.doc.cmp(&b.doc)));
    hits
}

// ------------------------------------------------------------------ filters

pub fn passes(a: &Asset, kind: Option<&str>, f: &Value) -> bool {
    if let Some(k) = kind {
        // audio includes music when asked for audio
        if a.kind != k && !(k == "audio" && a.kind == "music") {
            return false;
        }
    }
    let num = |k: &str| f.get(k).and_then(|v| v.as_f64());
    let tris = a.mesh.as_ref().map(|m| m.triangles as f64);
    if let Some(v) = num("min_tris")
        && tris.is_none_or(|t| t < v)
    {
        return false;
    }
    if let Some(v) = num("max_tris")
        && tris.is_none_or(|t| t > v)
    {
        return false;
    }
    let size = a.mesh.as_ref().map(|m| m.size_m as f64);
    if let Some(v) = num("min_size")
        && size.is_none_or(|s| s < v)
    {
        return false;
    }
    if let Some(v) = num("max_size")
        && size.is_none_or(|s| s > v)
    {
        return false;
    }
    if let Some(b) = f.get("has_skeleton").and_then(|v| v.as_bool())
        && a.mesh.as_ref().is_some_and(|m| !m.bones.is_empty()) != b
    {
        return false;
    }
    if let Some(b) = f.get("has_animation").and_then(|v| v.as_bool())
        && a.mesh.as_ref().is_some_and(|m| !m.clips.is_empty()) != b
    {
        return false;
    }
    let contains = |k: &str, have: Option<&str>| match f.get(k).and_then(|v| v.as_str()) {
        Some(want) => have.is_some_and(|h| h.to_lowercase().contains(&want.to_lowercase())),
        None => true,
    };
    contains("licence", a.licence.as_ref().map(|l| l.licence.as_str()))
        && contains("license", a.licence.as_ref().map(|l| l.licence.as_str()))
        && contains("origin", a.licence.as_ref().map(|l| l.origin.as_str()))
        && contains("format", Some(a.format.as_str()))
        && contains("pbr_role", a.texture.as_ref().map(|t| t.pbr_role.as_str()))
        && match f.get("root").and_then(|v| v.as_str()) {
            Some(r) => norm(&a.root) == norm(r) || a.root.to_lowercase().contains(&r.to_lowercase()),
            None => true,
        }
}

pub fn summary(a: &Asset, score: f32, why: &[String]) -> Value {
    let mut v = json!({"id": a.id, "path": a.path, "name": a.name, "kind": a.kind, "format": a.format, "score": (score * 1000.0).round() / 1000.0, "why": why});
    if let Some(m) = &a.mesh {
        v["triangles"] = json!(m.triangles);
        v["size_m"] = json!((m.size_m * 100.0).round() / 100.0);
        if !m.bones.is_empty() {
            v["bones"] = json!(m.bones.len());
        }
        if !m.clips.is_empty() {
            v["clips"] = json!(m.clips.iter().map(|c| &c.name).collect::<Vec<_>>());
        }
    }
    if let Some(t) = &a.texture {
        v["resolution"] = json!([t.width, t.height]);
        if !t.pbr_role.is_empty() {
            v["pbr_role"] = json!(t.pbr_role);
        }
    }
    if let Some(au) = &a.audio {
        v["duration"] = json!((au.duration * 100.0).round() / 100.0);
    }
    if let Some(l) = &a.licence {
        v["licence"] = json!(l.licence);
    }
    v
}

// ------------------------------------------------------------------ the tool

pub struct Query<'a> {
    pub text: &'a str,
    pub kind: Option<&'a str>,
    pub filters: &'a Value,
    pub limit: usize,
}

/// Search one clause (with style words carried from the others).
fn search_clause(idx: &Index, si: &SearchIndex, clause: &str, carried: &[String], q: &Query, emb: Option<&EmbQuery>) -> Vec<Value> {
    let own = query_words(clause);
    let mut qws: Vec<QWord> = own.iter().map(|w| expand(w, false)).collect();
    for c in carried {
        if !own.contains(c) {
            qws.push(expand(c, true));
        }
    }
    let mut hits = rank(si, &qws);
    if let Some(e) = emb {
        mix_embeddings(&mut hits, e, idx);
    }
    hits.into_iter().filter(|h| passes(&idx.assets[h.doc], q.kind, q.filters)).take(q.limit).map(|h| summary(&idx.assets[h.doc], h.score, &h.why)).collect()
}

pub fn search(store: &Store, q: &Query) -> Result<Value, String> {
    let idx = index::load(store);
    if idx.assets.is_empty() {
        return Err("the asset index is empty: add roots with asset_roots, then run index_assets".into());
    }
    let si = search_index(&idx);
    if query_words(q.text).is_empty() {
        // filters only
        let mut list: Vec<&Asset> = idx.assets.iter().filter(|a| passes(a, q.kind, q.filters)).collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        let total = list.len();
        return Ok(json!({"results": list.into_iter().take(q.limit).map(|a| summary(a, 0.0, &[])).collect::<Vec<_>>(), "total": total}));
    }
    let cfg = store.config();
    let emb = embed_query(store, &cfg, q.text).ok().flatten();
    let parts = clauses(q.text);
    if parts.len() == 1 {
        let r = search_clause(&idx, &si, &parts[0], &[], q, emb.as_ref());
        return Ok(json!({"results": r, "embeddings": emb.is_some()}));
    }
    // style words of every clause apply softly to all of them
    let mut style: Vec<String> = vec![];
    for p in &parts {
        for w in query_words(p) {
            if is_style(&stem(&w)) && !style.contains(&w) {
                style.push(w);
            }
        }
    }
    let mut groups = vec![];
    let mut merged: Vec<Value> = vec![];
    let mut seen = HashSet::new();
    for p in &parts {
        let pe = embed_query(store, &cfg, &format!("{p} {}", style.join(" "))).ok().flatten();
        let r = search_clause(&idx, &si, p, &style, q, pe.as_ref());
        for v in &r {
            if seen.insert(v["id"].as_str().unwrap_or("").to_string()) {
                let mut v = v.clone();
                v["clause"] = json!(p);
                merged.push(v);
            }
        }
        groups.push(json!({"clause": p, "results": r}));
    }
    Ok(json!({"results": merged, "groups": groups, "shared_style": style, "embeddings": emb.is_some()}))
}

/// Assets like `a`: same kind, shared words, similar size and detail.
pub fn similar(store: &Store, target: &str, q: &Query) -> Result<Value, String> {
    let idx = index::load(store);
    let a = idx.get_id(target).or_else(|| idx.get_path(target)).ok_or_else(|| format!("{target} is not in the index (run index_assets, or pass an id from search_assets)"))?.clone();
    let si = search_index(&idx);
    let mut ws: Vec<String> = words(&a.name).into_iter().filter(|w| w.len() > 1 && !w.chars().all(|c| c.is_ascii_digit())).collect();
    for t in &a.tags {
        if !ws.contains(t) {
            ws.push(t.clone());
        }
    }
    let qws: Vec<QWord> = ws.iter().map(|w| expand(w, false)).collect();
    let hits = rank(&si, &qws);
    let top = hits.first().map(|h| h.score).unwrap_or(1.0).max(1e-3);
    let kind = q.kind.unwrap_or(a.kind.as_str());
    let mut out: Vec<(f32, Value)> = hits
        .into_iter()
        .filter(|h| idx.assets[h.doc].id != a.id && passes(&idx.assets[h.doc], Some(kind), q.filters))
        .map(|h| {
            let b = &idx.assets[h.doc];
            let mut why = h.why.clone();
            let mut stat = 0.5;
            if let (Some(ma), Some(mb)) = (&a.mesh, &b.mesh) {
                let tr = ((ma.triangles.max(1) as f32) / (mb.triangles.max(1) as f32)).ln().abs();
                let sz = ((ma.size_m.max(1e-3)) / (mb.size_m.max(1e-3))).ln().abs();
                stat = 0.5 / (1.0 + tr) + 0.5 / (1.0 + 2.0 * sz);
                if sz < 0.3 {
                    why.push(format!("similar size ({:.2} m)", mb.size_m));
                }
                if ma.bones.len() > 3 && ma.bones == mb.bones {
                    why.push("same skeleton".into());
                }
            }
            if let (Some(ta), Some(tb)) = (&a.texture, &b.texture)
                && ta.width == tb.width
                && ta.height == tb.height
            {
                stat = 0.8;
                why.push(format!("same resolution {}x{}", tb.width, tb.height));
            }
            if b.hash == a.hash {
                why.push("identical file (duplicate)".into());
            }
            let s = 0.7 * (h.score / top) + 0.3 * stat;
            (s, summary(b, s, &why))
        })
        .collect();
    out.sort_by(|x, y| y.0.total_cmp(&x.0));
    Ok(json!({"like": summary(&a, 1.0, &[]), "results": out.into_iter().take(q.limit).map(|x| x.1).collect::<Vec<_>>()}))
}

pub fn search_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let empty = json!({});
    let q = Query {
        text: p["query"].as_str().unwrap_or(""),
        kind: p["kind"].as_str(),
        filters: p.get("filters").filter(|f| f.is_object()).unwrap_or(&empty),
        limit: p["limit"].as_u64().unwrap_or(20) as usize,
    };
    if let Some(like) = p["like"].as_str() {
        return similar(store, like, &q);
    }
    if q.text.trim().is_empty() && p.get("kind").is_none() && q.filters.as_object().is_none_or(|m| m.is_empty()) {
        return Err("pass query (words), like (an asset), or kind/filters".into());
    }
    search(store, &q)
}

// ------------------------------------------------------------------ embeddings

/// Embeddings of the indexed assets, kept in `index.emb`: "AEMB", dim (u32), count (u32), then
/// per asset its id (16 hex bytes) and `dim` f32 values.
pub struct Embeddings {
    pub dim: usize,
    pub vecs: HashMap<String, Vec<f32>>,
}

pub fn load_embeddings(store: &Store) -> Option<Embeddings> {
    let b = std::fs::read(store.emb_path()).ok()?;
    if b.len() < 12 || &b[0..4] != b"AEMB" {
        return None;
    }
    let dim = u32::from_le_bytes(b[4..8].try_into().ok()?) as usize;
    let n = u32::from_le_bytes(b[8..12].try_into().ok()?) as usize;
    let rec = 16 + dim * 4;
    let mut vecs = HashMap::with_capacity(n.min((b.len() - 12) / rec));
    for i in 0..n {
        let o = 12 + i * rec;
        if o + rec > b.len() {
            break;
        }
        let id = String::from_utf8_lossy(&b[o..o + 16]).to_string();
        let v: Vec<f32> = b[o + 16..o + rec].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        vecs.insert(id, v);
    }
    Some(Embeddings { dim, vecs })
}

fn save_embeddings(store: &Store, e: &Embeddings) -> Result<(), String> {
    let mut b = b"AEMB".to_vec();
    b.extend_from_slice(&(e.dim as u32).to_le_bytes());
    let good: Vec<(&String, &Vec<f32>)> = e.vecs.iter().filter(|(id, v)| id.len() == 16 && v.len() == e.dim).collect();
    b.extend_from_slice(&(good.len() as u32).to_le_bytes());
    for (id, v) in good {
        b.extend_from_slice(id.as_bytes());
        for x in v {
            b.extend_from_slice(&x.to_le_bytes());
        }
    }
    super::write_atomic(&store.emb_path(), &b)
}

/// The text an asset is embedded from.
pub fn asset_text(a: &Asset) -> String {
    let mut s = format!("{} {}: {}", a.kind, words(&a.name).join(" "), a.tags.join(" "));
    if let Some(m) = &a.mesh
        && !m.clips.is_empty()
    {
        s.push_str(&format!(" animations {}", m.clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" ")));
    }
    s
}

/// Embed assets that have no vector yet (or were re-read). Returns how many were embedded.
pub fn update_embeddings(store: &Store, cfg: &Config, assets: &[Asset], fresh: &[String]) -> Result<usize, String> {
    let mut e = load_embeddings(store).unwrap_or(Embeddings { dim: 0, vecs: HashMap::new() });
    let live: HashSet<&str> = assets.iter().map(|a| a.id.as_str()).collect();
    e.vecs.retain(|k, _| live.contains(k.as_str()));
    let todo: Vec<&Asset> = assets.iter().filter(|a| !e.vecs.contains_key(&a.id) || fresh.contains(&a.id)).collect();
    let mut n = 0;
    for chunk in todo.chunks(64) {
        let texts: Vec<String> = chunk.iter().map(|a| asset_text(a)).collect();
        let vs = embed(cfg, &texts)?;
        for (a, v) in chunk.iter().zip(vs) {
            if e.dim == 0 {
                e.dim = v.len();
            }
            if v.len() == e.dim {
                e.vecs.insert(a.id.clone(), normalise(v));
                n += 1;
            }
        }
        // keep progress if a later chunk fails
        save_embeddings(store, &e)?;
    }
    save_embeddings(store, &e)?;
    Ok(n)
}

fn normalise(mut v: Vec<f32>) -> Vec<f32> {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if l > 0.0 {
        for x in &mut v {
            *x /= l;
        }
    }
    v
}

pub struct EmbQuery {
    vec: Vec<f32>,
    store: Arc<Embeddings>,
}

static EMB_CACHE: Mutex<Option<(std::path::PathBuf, u64, Arc<Embeddings>)>> = Mutex::new(None);

fn embed_query(store: &Store, cfg: &Config, text: &str) -> Result<Option<EmbQuery>, String> {
    if cfg.embeddings_url.is_empty() {
        return Ok(None);
    }
    let path = store.emb_path();
    let stamp = std::fs::metadata(&path).map(|m| m.len() ^ m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)).unwrap_or(0);
    let embs = {
        let mut c = EMB_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        match c.as_ref() {
            Some((p, s, e)) if *p == path && *s == stamp => e.clone(),
            _ => {
                let Some(e) = load_embeddings(store) else { return Ok(None) };
                let e = Arc::new(e);
                *c = Some((path, stamp, e.clone()));
                e
            }
        }
    };
    let v = embed(cfg, &[text.to_string()])?.into_iter().next().ok_or("no embedding returned")?;
    if v.len() != embs.dim {
        return Ok(None);
    }
    Ok(Some(EmbQuery { vec: normalise(v), store: embs }))
}

/// Blend cosine similarity into BM25 hits, and add assets found only by meaning.
fn mix_embeddings(hits: &mut Vec<Hit>, e: &EmbQuery, idx: &Index) {
    let top = hits.first().map(|h| h.score).unwrap_or(1.0).max(1e-3);
    let cos = |id: &str| e.store.vecs.get(id).map(|v| v.iter().zip(&e.vec).map(|(a, b)| a * b).sum::<f32>()).unwrap_or(0.0);
    let mut have: HashSet<usize> = HashSet::new();
    for h in hits.iter_mut() {
        let c = cos(&idx.assets[h.doc].id);
        h.score = 0.6 * (h.score / top) + 0.4 * c.max(0.0);
        have.insert(h.doc);
    }
    let mut extra: Vec<Hit> = idx
        .assets
        .iter()
        .enumerate()
        .filter(|(i, _)| !have.contains(i))
        .filter_map(|(i, a)| {
            let c = cos(&a.id);
            (c > 0.5).then(|| Hit { doc: i, score: 0.4 * c, why: vec![format!("meaning (embedding similarity {c:.2})")] })
        })
        .collect();
    hits.append(&mut extra);
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
}

/// POST texts to the OpenAI-compatible endpoint; returns one vector per text.
pub fn embed(cfg: &Config, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    let mut body = json!({"input": texts});
    if !cfg.embeddings_model.is_empty() {
        body["model"] = json!(cfg.embeddings_model);
    }
    let resp = http_post_json(&cfg.embeddings_url, &body)?;
    let data = resp.get("data").and_then(|d| d.as_array()).ok_or_else(|| format!("embeddings endpoint replied without data: {}", resp.to_string().chars().take(200).collect::<String>()))?;
    let mut out: Vec<(usize, Vec<f32>)> = data
        .iter()
        .enumerate()
        .map(|(i, d)| (d.get("index").and_then(|x| x.as_u64()).map(|x| x as usize).unwrap_or(i), d.get("embedding").and_then(|e| e.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()).unwrap_or_default()))
        .collect();
    out.sort_by_key(|x| x.0);
    if out.len() != texts.len() {
        return Err(format!("embeddings endpoint returned {} vectors for {} texts", out.len(), texts.len()));
    }
    Ok(out.into_iter().map(|x| x.1).collect())
}

/// Minimal HTTP/1.1 POST for plain http:// endpoints on the local network (no TLS).
pub fn http_post_json(url: &str, body: &Value) -> Result<Value, String> {
    let rest = url.strip_prefix("http://").ok_or("only http:// endpoints are supported")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let addr = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:80") };
    use std::net::ToSocketAddrs;
    let sock = addr.to_socket_addrs().map_err(|e| format!("cannot resolve {hostport}: {e}"))?.next().ok_or("no address")?;
    let mut s = std::net::TcpStream::connect_timeout(&sock, std::time::Duration::from_secs(5)).map_err(|e| format!("cannot reach {url}: {e}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(120))).ok();
    let b = body.to_string();
    let req = format!("POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = vec![];
    s.take(256 << 20).read_to_end(&mut raw).map_err(|e| format!("reading the reply from {url}: {e}"))?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("malformed HTTP reply")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
    let mut payload = raw[split + 4..].to_vec();
    let status: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    if head.contains("transfer-encoding: chunked") {
        let mut out = vec![];
        let mut o = 0;
        while let Some(e) = payload[o..].windows(2).position(|w| w == b"\r\n") {
            let n = usize::from_str_radix(String::from_utf8_lossy(&payload[o..o + e]).trim(), 16).unwrap_or(0);
            if n == 0 {
                break;
            }
            let st = o + e + 2;
            out.extend_from_slice(&payload[st..st.saturating_add(n).min(payload.len())]);
            o = st.saturating_add(n).saturating_add(2);
            if o >= payload.len() {
                break;
            }
        }
        payload = out;
    }
    if !(200..300).contains(&status) {
        return Err(format!("{url} replied HTTP {status}: {}", String::from_utf8_lossy(&payload).chars().take(200).collect::<String>()));
    }
    serde_json::from_slice(&payload).map_err(|e| format!("bad JSON from {url}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    #[test]
    fn stemming_meets() {
        assert_eq!(stem("refrigerator"), stem("refrigerated"));
        assert_eq!(stem("refrigerators"), stem("refrigerator"));
        assert_eq!(stem("shops"), "shop");
        assert_eq!(stem("weathered"), stem("weathering"));
        assert_eq!(stem("stores"), stem("store"));
        assert_eq!(stem("displays"), "display");
        assert_eq!(stem("vehicles"), stem("vehicle"));
        assert_eq!(stem("1950s"), "1950s");
        assert!(is_style(&stem("weathered")) && is_style(&stem("american")) && !is_style(&stem("fridge")));
    }

    fn lib(name: &str) -> Store {
        let d = tmpdir(name);
        let lib = d.join("lib");
        let files = [
            "Buildings/USA/Weathered_Convenience_Store_A.glb",
            "Buildings/USA/Clean_Office_Block.glb",
            "Interiors/Shop/Refrigerator_Display_Glass.glb",
            "Interiors/Shop/Checkout_Counter.glb",
            "Interiors/Home/Kitchen_Fridge.glb",
            "Props/Parking/Bollard_Rusty.glb",
            "Props/Parking/Parking_Lot_Lines_Decal.glb",
            "Vehicles/1980s/American_Sedan_Weathered.glb",
            "Vehicles/Modern/Sports_Coupe.glb",
            "Nature/Oak_Tree.glb",
        ];
        for f in files {
            let p = lib.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            write_mesh(&p, &cube(1.0 + f.len() as f32 * 0.01));
        }
        let st = Store { dir: d.join("assets") };
        super::super::roots_tool(&st, &json!({"add": lib.to_str().unwrap()})).unwrap();
        index::index_tool(&st, &json!({"wait": true})).unwrap();
        st
    }

    fn names(v: &Value) -> Vec<String> {
        v.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn ranking_with_synonyms_and_clauses() {
        let st = lib("search_rank");
        // synonym: "shop" finds the convenience store; "cooler" finds refrigerators and fridges
        let r = search_tool(&st, &json!({"query": "shop"})).unwrap();
        assert!(names(&r["results"]).iter().any(|n| n.contains("Convenience_Store")), "{r}");
        let r = search_tool(&st, &json!({"query": "cooler"})).unwrap();
        let n = names(&r["results"]);
        assert!(n.iter().any(|x| x.contains("Refrigerator")) && n.iter().any(|x| x.contains("Fridge")), "{n:?}");
        let why = r["results"][0]["why"][0].as_str().unwrap();
        assert!(why.contains('~'), "{why}");
        // "vehicle" finds cars; the weathered American one first for "old american car"
        let r = search_tool(&st, &json!({"query": "weathered american car"})).unwrap();
        assert_eq!(names(&r["results"])[0], "American_Sedan_Weathered", "{r}");
        // exact words outrank synonyms
        let r = search_tool(&st, &json!({"query": "fridge"})).unwrap();
        assert_eq!(names(&r["results"])[0], "Kitchen_Fridge");
        // Ben's question, split into groups sharing the style words
        let r = search_tool(&st, &json!({"query": "Find weathered American convenience stores, compatible interiors, refrigerated displays, parking lot props and period-appropriate vehicles", "limit": 3})).unwrap();
        let groups = r["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 5, "{r}");
        assert_eq!(names(&groups[0]["results"])[0], "Weathered_Convenience_Store_A");
        assert_eq!(names(&groups[2]["results"])[0], "Refrigerator_Display_Glass");
        assert!(names(&groups[3]["results"]).iter().any(|n| n.contains("Parking")));
        // the weathered American sedan beats the modern coupe thanks to the carried style words
        assert_eq!(names(&groups[4]["results"])[0], "American_Sedan_Weathered", "{}", groups[4]);
        assert!(r["shared_style"].as_array().unwrap().iter().any(|s| s == "weathered"));
        // filters and like
        let r = search_tool(&st, &json!({"query": "tree", "filters": {"max_tris": 5}})).unwrap();
        assert!(r["results"].as_array().unwrap().is_empty());
        let r = search_tool(&st, &json!({"like": index::load(&st).assets.iter().find(|a| a.name == "Kitchen_Fridge").unwrap().path})).unwrap();
        assert_eq!(names(&r["results"])[0], "Refrigerator_Display_Glass", "{r}");
    }

    #[test]
    fn embeddings_from_a_local_endpoint() {
        let st = lib("search_emb");
        // a fake llama-server: vector = [has "tree", has "car", 1]
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for mut req in server.incoming_requests() {
                let mut b = String::new();
                req.as_reader().read_to_string(&mut b).unwrap();
                let v: Value = serde_json::from_str(&b).unwrap();
                let data: Vec<Value> = v["input"].as_array().unwrap().iter().enumerate().map(|(i, t)| {
                    let t = t.as_str().unwrap().to_lowercase();
                    let e = [if t.contains("tree") || t.contains("forest") { 1.0 } else { 0.0 }, if t.contains("sedan") || t.contains("coupe") || t.contains("automobile") { 1.0 } else { 0.0 }, 0.1];
                    json!({"index": i, "embedding": e})
                }).collect();
                let _ = req.respond(tiny_http::Response::from_string(json!({"data": data}).to_string()));
            }
        });
        super::super::roots_tool(&st, &json!({"embeddings_url": format!("http://127.0.0.1:{port}/v1/embeddings")})).unwrap();
        let r = index::index_tool(&st, &json!({"wait": true})).unwrap();
        assert_eq!(r["embedded"], 10, "{r}");
        // "forest" has no shared word with "Oak_Tree" and is not in its concept group: only meaning finds it
        let r = search_tool(&st, &json!({"query": "forest"})).unwrap();
        assert_eq!(names(&r["results"])[0], "Oak_Tree", "{r}");
        assert_eq!(r["embeddings"], true);
    }

    /// Load and search time for a 100k-asset index (run by hand: cargo test --release -- --ignored bench_100k --nocapture).
    #[test]
    #[ignore]
    fn bench_100k() {
        let d = tmpdir("bench");
        let st = Store { dir: d.clone() };
        let words_a = ["weathered", "clean", "american", "modern", "retro", "rusty", "wooden", "metal"];
        let words_b = ["store", "fridge", "sedan", "barrel", "crate", "chair", "lamp", "sign", "door", "truck", "shelf", "tree"];
        let assets: Vec<Asset> = (0..100_000)
            .map(|i| {
                let name = format!("{}_{}_{i:05}", words_a[i % words_a.len()], words_b[(i / 8) % words_b.len()]);
                let rel = format!("Pack{}/{}/{name}.glb", i % 37, words_b[(i / 3) % words_b.len()]);
                let path = format!("//nas/lib/{rel}");
                Asset { id: index::asset_id(&path), tags: index::tags_for(&rel), path, root: "//nas/lib".into(), rel, name, kind: "model".into(), format: "glb".into(), size: 1000 + i as u64, hash: format!("{i:016x}"), ..Default::default() }
            })
            .collect();
        index::save(&st, &assets).unwrap();
        let t = std::time::Instant::now();
        let idx = index::load(&st);
        println!("load: {:?} ({} assets)", t.elapsed(), idx.assets.len());
        let t = std::time::Instant::now();
        let si = search_index(&idx);
        println!("build search index: {:?} ({} terms)", t.elapsed(), si.postings.len());
        let t = std::time::Instant::now();
        let r = search(&st, &Query { text: "weathered american refrigerator", kind: None, filters: &json!({}), limit: 20 }).unwrap();
        println!("search: {:?} top {}", t.elapsed(), r["results"][0]["name"]);
        assert!(r["results"][0]["name"].as_str().unwrap().contains("fridge"));
    }
}
