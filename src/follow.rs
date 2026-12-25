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
