//! Processing-style lists: [`List<T>`] (alias for [`Vec<T>`]), convenience
//! verbs via [`ListExt`], and the [`list!`] macro (alias for `vec!`).

/// Processing-style alias for [`Vec<T>`].
pub type List<T> = Vec<T>;

/// Processing-style convenience methods for [`List<T>`] (and any [`Vec<T>`]).
pub trait ListExt<T> {
    /// Append `item` to the end of the list (same as `Vec::push`).
    fn add(&mut self, item: T);

    /// Return the number of items in the list (same as `Vec::len`).
    fn size(&self) -> usize;

    /// Remove every item for which `predicate` returns `true`.
    fn remove_where<F>(&mut self, predicate: F)
    where
        F: FnMut(&T) -> bool;

    /// Borrow a uniformly chosen random item from the list, or `None` if empty.
    fn random_item(&self) -> Option<&T>;
}

impl<T> ListExt<T> for Vec<T> {
    fn add(&mut self, item: T) {
        self.push(item);
    }

    fn size(&self) -> usize {
        self.len()
    }

    fn remove_where<F>(&mut self, mut predicate: F)
    where
        F: FnMut(&T) -> bool,
    {
        self.retain(|item| !predicate(item));
    }

    fn random_item(&self) -> Option<&T> {
        if self.is_empty() {
            return None;
        }
        let idx = (crate::random_unit() * self.len() as f32) as usize;
        let idx = idx.min(self.len() - 1);
        Some(&self[idx])
    }
}

/// Create a [`List`] with the given items (alias of `vec!`).
#[macro_export]
macro_rules! list {
    () => {
        ::std::vec::Vec::new()
    };
    ($elem:expr; $n:expr) => {
        ::std::vec![$elem; $n]
    };
    ($($x:expr),+ $(,)?) => {
        ::std::vec![$($x),+]
    };
}

/// A drawable, optionally updatable object that can be stored in a mixed
/// `List<Box<dyn Thing>>`.
pub trait Thing {
    /// Update this object's state for the next frame. Defaults to doing nothing.
    fn update(&mut self) {}

    /// Draw this object onto the canvas.
    fn draw(&self);
}

/// Convenience method for adding any [`Thing`] to a `List<Box<dyn Thing>>`
/// without writing `Box::new(...)`.
pub trait ThingListExt {
    /// Box `thing` and append it to the list.
    fn add_thing<T: Thing + 'static>(&mut self, thing: T);
}

impl ThingListExt for List<Box<dyn Thing>> {
    fn add_thing<T: Thing + 'static>(&mut self, thing: T) {
        self.push(Box::new(thing));
    }
}

/// Call [`Thing::update`] on every item in `things`, then [`Thing::draw`] on
/// every item.
pub fn update_and_draw(things: &mut List<Box<dyn Thing>>) {
    for thing in things.iter_mut() {
        thing.update();
    }
    for thing in things.iter() {
        thing.draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_size_work() {
        let mut items: List<i32> = List::new();
        assert_eq!(items.size(), 0);
        items.add(10);
        items.add(20);
        items.add(30);
        assert_eq!(items.size(), 3);
        assert_eq!(items, vec![10, 20, 30]);
    }

    #[test]
    fn remove_where_removes_matching_items() {
        let mut items = list![1, 2, 3, 4, 5, 6];
        items.remove_where(|x| x % 2 == 0);
        assert_eq!(items, vec![1, 3, 5]);
        assert_eq!(items.size(), 3);
    }

    #[test]
    fn random_item_handles_empty_and_non_empty() {
        let empty: List<i32> = list![];
        assert_eq!(empty.random_item(), None);

        crate::seed_random(42);
        let items = list!["a", "b", "c", "d"];
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let picked = *items.random_item().expect("non-empty list");
            assert!(items.contains(&picked));
            seen.insert(picked);
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn list_macro_supports_all_forms() {
        let empty: List<u8> = list![];
        assert!(empty.is_empty());
        assert_eq!(list![1, 2, 3], vec![1, 2, 3]);
        assert_eq!(list![1, 2, 3,], vec![1, 2, 3]);
        assert_eq!(list![7; 4], vec![7, 7, 7, 7]);
    }

    #[test]
    fn thing_mixed_list_add_thing_and_update_and_draw_work() {
        struct MovingDrop {
            x: f32,
            y: f32,
        }
        impl Thing for MovingDrop {
            fn update(&mut self) {
                self.y += 2.0;
            }
            fn draw(&self) {
                crate::rect(self.x, self.y, 1.0, 5.0);
            }
        }

        struct StaticDot {
            x: f32,
            y: f32,
        }
        impl Thing for StaticDot {
            // uses default no-op update()
            fn draw(&self) {
                crate::square(self.x, self.y, 4.0);
            }
        }

        let mut things: List<Box<dyn Thing>> = list![];
        things.add_thing(MovingDrop { x: 10.0, y: 1.0 });
        things.add_thing(StaticDot { x: 20.0, y: 30.0 });
        assert_eq!(things.size(), 2);

        let mut ctx = crate::Context::new(64, 64);
        crate::with_context(&mut ctx, || {
            crate::no_stroke();
            update_and_draw(&mut things);
        });
        let (_, fills, _, _) = ctx.take_commands();
        // Two filled quads = 12 vertices; drop moved from y=1.0 to y=3.0
        assert_eq!(fills.len(), 12);
        assert_eq!(fills[0].pos, [10.0, 3.0]);
        assert_eq!(fills[6].pos, [20.0, 30.0]);
    }
}
