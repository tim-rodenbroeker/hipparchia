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
}
