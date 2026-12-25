//! Following the entity list from frame to frame.
//!
//! What is worked out for an entity (its place on the planet, its collider) is kept by its place in the list. In a
//! city people come and go all the time, and one that goes moves everything after it up a place: thousands of
//! entities that have not changed at all. `Order` remembers which entity stood where and finds where one was.

/// How far from its place an entity is looked for. One that is not found is worked out anew.
const REACH: usize = 4096;

/// The ids of the list as it last was.
#[derive(Default)]
pub struct Order {
    ids: Vec<u32>,
}

impl Order {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Where the entity `id`, now at place `i`, stood before. `off` is how far the last one asked for had moved: its
    /// neighbours nearly always moved with it. Start a run with 0.
    pub fn was(&self, i: usize, id: u32, off: &mut isize) -> Option<usize> {
        let j = i.wrapping_add_signed(*off);
        if self.ids.get(j) == Some(&id) {
            return Some(j);
        }
        let n = self.ids.len();
        let from = i.min(n);
        // (things that went leave the rest further on in the old list than they are now)
        let on = self.ids[from..(i + REACH).min(n).max(from)].iter().position(|x| *x == id).map(|k| from + k);
        let j = on.or_else(|| {
            let low = i.saturating_sub(REACH).min(from);
            self.ids[low..from].iter().rposition(|x| *x == id).map(|k| low + k)
        })?;
        *off = j as isize - i as isize;
        Some(j)
    }

    /// Remember the list as it is now.
    pub fn set(&mut self, ids: impl Iterator<Item = u32>) {
        self.ids.clear();
        self.ids.extend(ids);
    }

    pub fn push(&mut self, id: u32) {
        self.ids.push(id);
    }

    pub fn put(&mut self, i: usize, id: u32) {
        self.ids[i] = id;
    }

    pub fn truncate(&mut self, n: usize) {
        self.ids.truncate(n);
    }
}

/// What came into a list of ids and what went out of it.
#[derive(Default, Debug, PartialEq)]
pub struct Changes {
    /// (id, its place in the new list)
    pub added: Vec<(u32, usize)>,
    pub removed: Vec<u32>,
}

/// How far on the one that comes next is looked for.
const AHEAD: usize = 64;

/// Compare two lists of ids. Nearly always they are the same, or a few have gone and a few have come at the end: so
/// both are walked side by side, and only what has no partner goes into a set.
pub fn changes(old: &[u32], new: &[u32]) -> Changes {
    let mut out = Changes::default();
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            i += 1;
            j += 1;
        } else if let Some(k) = old[i..(i + AHEAD).min(old.len())].iter().position(|x| *x == new[j]) {
            out.removed.extend(&old[i..i + k]);
            i += k;
        } else if let Some(k) = new[j..(j + AHEAD).min(new.len())].iter().position(|x| *x == old[i]) {
            out.added.extend((j..j + k).map(|j| (new[j], j)));
            j += k;
        } else {
            out.removed.push(old[i]);
            out.added.push((new[j], j));
            i += 1;
            j += 1;
        }
    }
    out.removed.extend(&old[i..]);
    out.added.extend((j..new.len()).map(|j| (new[j], j)));
    if !out.added.is_empty() && !out.removed.is_empty() {
        // (what only stands elsewhere now is in both)
        let came: rustc_hash::FxHashSet<u32> = out.added.iter().map(|x| x.0).collect();
        let went: rustc_hash::FxHashSet<u32> = out.removed.iter().copied().collect();
        out.added.retain(|x| !went.contains(&x.0));
        out.removed.retain(|x| !came.contains(x));
    }
    out
}

/// Finds a few entities in the list, frame after frame, without a walk through all of it: each stands where it last did
/// or a little further to the front.
#[derive(Default)]
pub struct Finder {
    at: rustc_hash::FxHashMap<u32, usize>,
    /// how long the list was, and its last id, when it was last walked through
    walked: (usize, u32),
}

impl Finder {
    /// Where the entities `ids` stand in a list of `n`, whose id at a place is `id_at`. Those not in it are left out.
    pub fn find(&mut self, ids: impl Iterator<Item = u32>, n: usize, id_at: impl Fn(usize) -> u32) -> Vec<usize> {
        let mut now = rustc_hash::FxHashMap::with_capacity_and_hasher(self.at.len() + 8, Default::default());
        let mut lost = rustc_hash::FxHashSet::default();
        for id in ids {
            let near = self.at.get(&id).and_then(|&at| (at.saturating_sub(AHEAD)..(at + 1).min(n)).rev().find(|i| id_at(*i) == id));
            match near {
                Some(i) => _ = now.insert(id, i),
                None => _ = lost.insert(id),
            }
        }
        // (one that is not in the list at all is not looked for again until the list has changed)
        let list = (n, if n > 0 { id_at(n - 1) } else { 0 });
        if !lost.is_empty() && (list != self.walked || lost.iter().any(|id| self.at.contains_key(id))) {
            self.walked = list;
            for i in 0..n {
                if lost.is_empty() {
                    break;
                }
                let id = id_at(i);
                if lost.remove(&id) {
                    now.insert(id, i);
                }
            }
        }
        self.at = now;
        let mut out: Vec<usize> = self.at.values().copied().collect();
        out.sort_unstable();
        out
    }
}

/// Something kept for each entity of the list.
pub struct Kept<T> {
    order: Order,
    /// for each place in the list, where in `all` its entry is
    slot: Vec<u32>,
    all: Vec<T>,
    free: Vec<u32>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept { order: Order::default(), slot: vec![], all: vec![], free: vec![] }
    }
}

/// An entry that was worked out anew: the place in the list and what to keep.
pub type New<T> = (usize, T);

impl<T> Kept<T> {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What is kept for entity `id`, now at place `i` (`off`: see `Order::was`).
    pub fn get(&self, i: usize, id: u32, off: &mut isize) -> Option<&T> {
        self.all.get(*self.slot.get(self.order.was(i, id, off)?)? as usize)
    }

    /// The list is now `ids`; keep these new entries. `moved`: some entity was not at its old place.
    pub fn update(&mut self, n: usize, id: impl Fn(usize) -> u32, moved: bool, new: impl Iterator<Item = New<T>>) {
        if moved || n != self.slot.len() {
            let mut used = vec![false; self.all.len()];
            let mut off = 0;
            let slot: Vec<u32> = (0..n)
                .map(|i| match self.order.was(i, id(i), &mut off).map(|j| self.slot[j]) {
                    // (an id that is there twice has its entry once)
                    Some(k) if k != u32::MAX && !std::mem::replace(&mut used[k as usize], true) => k,
                    _ => u32::MAX,
                })
                .collect();
            self.slot = slot;
            self.order.set((0..n).map(id));
            self.free.clear();
            self.free.extend((0..used.len() as u32).filter(|k| !used[*k as usize]));
        }
        for (i, x) in new {
            let k = self.slot[i];
            if k != u32::MAX {
                self.all[k as usize] = x;
            } else if let Some(k) = self.free.pop() {
                self.slot[i] = k;
                self.all[k as usize] = x;
            } else {
                self.slot[i] = self.all.len() as u32;
                self.all.push(x);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame: read what is kept for every entity, work out what is missing. Returns how many were.
    fn frame(k: &mut Kept<u32>, list: &[u32]) -> usize {
        let (mut off, mut new, mut moved) = (0, vec![], false);
        for (i, id) in list.iter().enumerate() {
            match k.get(i, *id, &mut off) {
                Some(x) => assert_eq!(*x, id * 10),
                None => new.push((i, id * 10)),
            }
            moved |= off != 0 || k.order.ids.get(i) != Some(id);
        }
        let n = new.len();
        k.update(list.len(), |i| list[i], moved, new.into_iter());
        n
    }

    #[test]
    fn what_came_and_went_is_told_wherever_it_stood() {
        let old: Vec<u32> = (1..=1000).collect();
        assert_eq!(changes(&old, &old), Changes::default());
        // three go from the middle, two come at the end
        let mut new: Vec<u32> = old.iter().copied().filter(|x| ![5, 400, 401].contains(x)).collect();
        new.extend([2000, 2001]);
        assert_eq!(changes(&old, &new), Changes { added: vec![(2000, 997), (2001, 998)], removed: vec![5, 400, 401] });
        // the last one takes the place of one that went: it has only moved
        let mut swapped = old.clone();
        swapped.swap_remove(10);
        assert_eq!(changes(&old, &swapped), Changes { added: vec![], removed: vec![11] });
        // everything in another order, and everything new
        let back: Vec<u32> = old.iter().rev().copied().collect();
        assert_eq!(changes(&old, &back), Changes::default());
        let c = changes(&old, &(5000..5010).collect::<Vec<_>>());
        assert_eq!((c.added.len(), c.removed.len()), (10, 1000));
        assert_eq!(changes(&[], &[7]).added, vec![(7, 0)]);
        assert_eq!(changes(&[7], &[]).removed, vec![7]);
    }

    #[test]
    fn people_are_found_without_a_walk_through_the_list() {
        let mut list: Vec<u32> = (1..=5000).collect();
        let looks = std::cell::Cell::new(0);
        let mut f = Finder::default();
        let mut find = |list: &[u32], ids: &[u32]| {
            looks.set(0);
            let at = f.find(ids.iter().copied(), list.len(), |i| {
                looks.set(looks.get() + 1);
                list[i]
            });
            (at.iter().map(|i| list[*i]).collect::<Vec<_>>(), looks.get())
        };
        // those that are gone (or never were) are left out, and nobody comes twice
        assert_eq!(find(&list, &[4000, 7, 9999, 7]).0, vec![7, 4000]);
        let (who, n) = find(&list, &[4000, 7, 9999]);
        assert_eq!(who, vec![7, 4000]);
        assert!(n < 10, "{n} looks at a list that has not changed");
        // some before them go, one comes at the end
        list.retain(|x| !(100..120).contains(x));
        list.push(6000);
        assert_eq!(find(&list, &[4000, 7]).0, vec![7, 4000]);
        assert!(find(&list, &[4000, 7]).1 < 10);
        // one of them goes, another is new to the finder
        list.retain(|x| *x != 7);
        assert_eq!(find(&list, &[4000, 7, 6000]).0, vec![4000, 6000]);
        assert_eq!(find(&[], &[4000]).0, Vec::<u32>::new());
    }

    #[test]
    fn what_did_not_change_is_not_worked_out_again() {
        let mut k = Kept::default();
        let mut list: Vec<u32> = (1..=5000).collect();
        assert_eq!(frame(&mut k, &list), 5000);
        assert_eq!(frame(&mut k, &list), 0);
        // some go from the middle, new ones come at the end
        list.retain(|x| ![17, 900, 901, 3000].contains(x));
        list.extend([6000, 6001]);
        assert_eq!(frame(&mut k, &list), 2);
        // one from the tail takes the place of one that goes
        list.swap_remove(4000);
        assert_eq!(frame(&mut k, &list), 0);
        // one comes in the middle
        list.insert(100, 7000);
        assert_eq!(frame(&mut k, &list), 1);
        assert_eq!(frame(&mut k, &list), 0);
        assert!(k.all.len() <= 5002, "slots are used again: {}", k.all.len());
        list.clear();
        assert_eq!(frame(&mut k, &list), 0);
        assert_eq!(frame(&mut k, &[5, 5, 6]), 3);
        assert_eq!(frame(&mut k, &[5, 5, 6]), 0);
    }
}
