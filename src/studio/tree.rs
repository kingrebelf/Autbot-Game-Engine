//! The scene hierarchy panel's data: a tree of entities by parent, flattened into rows for drawing, with a
//! search filter, folding and the checks re-parenting needs. Pure data, unit-tested.

use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// One entity as the tree needs it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Node {
    pub id: u32,
    pub name: String,
    pub mesh: String,
    /// 0 = no parent.
    pub parent: u32,
    pub tags: Vec<String>,
}

impl Node {
    /// What the tree shows: the name, else the mesh, with the id.
    pub fn label(&self) -> String {
        if self.name.is_empty() { format!("{} #{}", short_mesh(&self.mesh), self.id) } else { format!("{} #{}", self.name, self.id) }
    }

    fn matches(&self, f: &str) -> bool {
        f.is_empty()
            || self.name.to_lowercase().contains(f)
            || self.mesh.to_lowercase().contains(f)
            || self.tags.iter().any(|t| t.to_lowercase().contains(f))
            || f.strip_prefix('#').and_then(|n| n.parse::<u32>().ok()) == Some(self.id)
    }
}

/// The file name of a glTF path, or the mesh name itself.
pub fn short_mesh(m: &str) -> &str {
    m.rsplit(['/', '\\']).next().unwrap_or(m)
}

/// One line of the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: u32,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
}

/// Flatten the tree into rows. Children appear under expanded parents, sorted by id. With a filter (matched
/// against name, mesh, tags or `#id`, case-insensitive) the matches are shown with their ancestors, all unfolded.
/// Entities whose parent is missing are roots; a loop in the data cannot hang it.
pub fn build_rows(nodes: &[Node], expanded: &HashSet<u32>, filter: &str) -> Vec<Row> {
    let f = filter.trim().to_lowercase();
    let ids: HashSet<u32> = nodes.iter().map(|n| n.id).collect();
    let mut children: HashMap<u32, Vec<&Node>> = HashMap::new();
    for n in nodes {
        let p = if n.parent != 0 && n.parent != n.id && ids.contains(&n.parent) { n.parent } else { 0 };
        children.entry(p).or_default().push(n);
    }
    for v in children.values_mut() {
        v.sort_by_key(|n| n.id);
    }
    // with a filter: keep the matches and every ancestor of a match
    let keep: Option<HashSet<u32>> = (!f.is_empty()).then(|| {
        let by_id: HashMap<u32, &Node> = nodes.iter().map(|n| (n.id, n)).collect();
        let mut k = HashSet::new();
        for n in nodes.iter().filter(|n| n.matches(&f)) {
            let mut cur = Some(n);
            let mut steps = 0;
            while let Some(c) = cur {
                if !k.insert(c.id) || steps > nodes.len() {
                    break;
                }
                steps += 1;
                cur = by_id.get(&c.parent).copied().filter(|p| p.id != c.id);
            }
        }
        k
    });
    let mut rows = vec![];
    let mut seen = HashSet::new();
    let mut stack: Vec<(&Node, usize)> = children.get(&0).map(|v| v.iter().rev().map(|n| (*n, 0)).collect()).unwrap_or_default();
    while let Some((n, depth)) = stack.pop() {
        if !seen.insert(n.id) {
            continue;
        }
        if keep.as_ref().is_some_and(|k| !k.contains(&n.id)) {
            continue;
        }
        let kids: Vec<&Node> = children.get(&n.id).map(|v| v.iter().copied().filter(|c| keep.as_ref().is_none_or(|k| k.contains(&c.id))).collect()).unwrap_or_default();
        let open = keep.is_some() || expanded.contains(&n.id);
        rows.push(Row { id: n.id, depth, has_children: !kids.is_empty(), expanded: open && !kids.is_empty() });
        if open {
            for c in kids.iter().rev() {
                stack.push((c, depth + 1));
            }
        }
    }
    rows
}

/// Whether making `new_parent` the parent of `child` would make a loop (a parent cannot become its own
/// descendant). Parent 0 (none) never loops.
pub fn would_cycle(nodes: &[Node], child: u32, new_parent: u32) -> bool {
    if new_parent == 0 {
        return false;
    }
    if new_parent == child {
        return true;
    }
    let parent_of: HashMap<u32, u32> = nodes.iter().map(|n| (n.id, n.parent)).collect();
    let mut cur = new_parent;
    for _ in 0..=nodes.len() {
        match parent_of.get(&cur) {
            Some(&p) if p == child => return true,
            Some(&p) if p != 0 => cur = p,
            _ => return false,
        }
    }
    true
}

/// Every descendant of `id` (children, their children...).
pub fn descendants(nodes: &[Node], id: u32) -> Vec<u32> {
    let mut out = vec![];
    let mut seen = HashSet::from([id]);
    let mut frontier = vec![id];
    while let Some(p) = frontier.pop() {
        for n in nodes.iter().filter(|n| n.parent == p) {
            if seen.insert(n.id) {
                out.push(n.id);
                frontier.push(n.id);
            }
        }
    }
    out
}

/// (id, parent) pairs from a `hierarchy` tool result, whatever its exact shape: any object with an `id` and a
/// `children` array (nested), at any depth, or flat objects with `id` and `parent`.
pub fn parse_hierarchy(v: &Value) -> Vec<(u32, u32)> {
    fn walk(v: &Value, parent: u32, out: &mut Vec<(u32, u32)>, depth: usize) {
        if depth > 256 {
            return;
        }
        match v {
            Value::Array(a) => a.iter().for_each(|x| walk(x, parent, out, depth + 1)),
            Value::Object(m) => {
                if let Some(id) = m.get("id").and_then(Value::as_u64) {
                    let id = id as u32;
                    let p = m.get("parent").and_then(Value::as_u64).map(|p| p as u32).unwrap_or(parent);
                    out.push((id, p));
                    if let Some(c) = m.get("children") {
                        walk(c, id, out, depth + 1);
                    }
                } else {
                    m.values().for_each(|x| walk(x, parent, out, depth + 1));
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    walk(v, 0, &mut out, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn n(id: u32, name: &str, parent: u32) -> Node {
        Node { id, name: name.into(), mesh: "cube".into(), parent, tags: vec![] }
    }

    fn sample() -> Vec<Node> {
        vec![n(1, "house", 0), n(2, "door", 1), n(3, "window", 1), n(4, "knob", 2), n(5, "tree", 0), n(6, "orphan", 99)]
    }

    #[test]
    fn rows_follow_folding() {
        let nodes = sample();
        let rows = build_rows(&nodes, &HashSet::new(), "");
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 5, 6], "folded: roots only, orphan is a root");
        assert!(rows[0].has_children && !rows[0].expanded);
        let rows = build_rows(&nodes, &HashSet::from([1, 2]), "");
        assert_eq!(rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), vec![(1, 0), (2, 1), (4, 2), (3, 1), (5, 0), (6, 0)]);
    }

    #[test]
    fn filter_shows_matches_with_ancestors() {
        let nodes = sample();
        let rows = build_rows(&nodes, &HashSet::new(), "KNOB");
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2, 4]);
        let rows = build_rows(&nodes, &HashSet::new(), "#5");
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![5]);
        assert!(build_rows(&nodes, &HashSet::new(), "nothing like it").is_empty());
    }

    #[test]
    fn loops_in_data_do_not_hang() {
        let nodes = vec![n(1, "a", 2), n(2, "b", 1), n(3, "c", 3)];
        // 1 and 2 point at each other: neither is a root, so only the self-parented 3 shows; nothing hangs
        let rows = build_rows(&nodes, &HashSet::from([1, 2, 3]), "");
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![3]);
        let rows = build_rows(&nodes, &HashSet::new(), "a");
        assert!(rows.len() <= 3);
    }

    #[test]
    fn cycle_check() {
        let nodes = sample();
        assert!(would_cycle(&nodes, 1, 4), "house under its own knob");
        assert!(would_cycle(&nodes, 2, 2));
        assert!(!would_cycle(&nodes, 4, 5));
        assert!(!would_cycle(&nodes, 1, 0));
        let mut d = descendants(&nodes, 1);
        d.sort();
        assert_eq!(d, vec![2, 3, 4]);
    }

    #[test]
    fn hierarchy_results_of_any_shape() {
        let nested = json!({"roots": [{"id": 1, "name": "house", "children": [{"id": 2, "children": [{"id": 4}]}, {"id": 3}]}, {"id": 5}]});
        let mut got = parse_hierarchy(&nested);
        got.sort();
        assert_eq!(got, vec![(1, 0), (2, 1), (3, 1), (4, 2), (5, 0)]);
        let flat = json!([{"id": 7, "parent": 3}, {"id": 3}]);
        let mut got = parse_hierarchy(&flat);
        got.sort();
        assert_eq!(got, vec![(3, 0), (7, 3)]);
    }

    #[test]
    fn labels() {
        assert_eq!(n(3, "door", 0).label(), "door #3");
        let m = Node { id: 9, mesh: "models/props/crate.glb".into(), ..Default::default() };
        assert_eq!(m.label(), "crate.glb #9");
    }
}
