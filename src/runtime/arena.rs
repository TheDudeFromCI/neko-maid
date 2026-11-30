//! A small generational arena.

/// A generational handle into an [`Arena`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Id {
    /// The slot index.
    pub idx: u32,
    /// The generation of the slot when this handle was created.
    pub generation: u32,
}

impl Id {
    /// A handle that never refers to a live value.
    pub const NULL: Id = Id {
        idx: u32::MAX,
        generation: 0,
    };
}

/// A slot of the arena.
#[derive(Debug)]
struct Slot<T> {
    /// The current generation of the slot.
    generation: u32,
    /// The value, if occupied.
    value: Option<T>,
}

/// A vector of values addressed by generational handles. Removed slots are
/// reused, and stale handles are detected.
#[derive(Debug)]
pub(crate) struct Arena<T> {
    /// The slots.
    slots: Vec<Slot<T>>,
    /// Free slot indices.
    free: Vec<u32>,
    /// The number of live values.
    len: usize,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Arena<T> {
    /// Inserts a value, returning its handle.
    pub fn insert(&mut self, value: T) -> Id {
        self.len += 1;
        if let Some(idx) = self.free.pop() {
            let slot = &mut self.slots[idx as usize];
            slot.value = Some(value);
            Id {
                idx,
                generation: slot.generation,
            }
        } else {
            self.slots.push(Slot {
                generation: 0,
                value: Some(value),
            });
            Id {
                idx: self.slots.len() as u32 - 1,
                generation: 0,
            }
        }
    }

    /// Removes a value.
    pub fn remove(&mut self, id: Id) -> Option<T> {
        let slot = self.slots.get_mut(id.idx as usize)?;
        if slot.generation != id.generation || slot.value.is_none() {
            return None;
        }
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(id.idx);
        self.len -= 1;
        slot.value.take()
    }

    /// Returns a reference to a value, if the handle is live.
    #[inline]
    pub fn get(&self, id: Id) -> Option<&T> {
        let slot = self.slots.get(id.idx as usize)?;
        if slot.generation == id.generation {
            slot.value.as_ref()
        } else {
            None
        }
    }

    /// Returns a mutable reference to a value, if the handle is live.
    #[inline]
    pub fn get_mut(&mut self, id: Id) -> Option<&mut T> {
        let slot = self.slots.get_mut(id.idx as usize)?;
        if slot.generation == id.generation {
            slot.value.as_mut()
        } else {
            None
        }
    }

    /// Returns whether the handle is live.
    #[inline]
    pub fn contains(&self, id: Id) -> bool {
        self.get(id).is_some()
    }

    /// Returns the number of live values.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.len
    }
}

impl<T> std::ops::Index<Id> for Arena<T> {
    type Output = T;

    #[inline]
    fn index(&self, id: Id) -> &T {
        self.get(id).expect("stale arena handle")
    }
}

impl<T> std::ops::IndexMut<Id> for Arena<T> {
    #[inline]
    fn index_mut(&mut self, id: Id) -> &mut T {
        self.get_mut(id).expect("stale arena handle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_handles() {
        let mut a = Arena::default();
        let x = a.insert(1);
        assert_eq!(a.get(x), Some(&1));
        a.remove(x);
        let y = a.insert(2);
        assert_eq!(x.idx, y.idx);
        assert_eq!(a.get(x), None);
        assert_eq!(a.get(y), Some(&2));
        assert_eq!(a.len(), 1);
    }
}
