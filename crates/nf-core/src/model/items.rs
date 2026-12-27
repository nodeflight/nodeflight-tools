// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Items with unique names.

use std::slice;

/// Item that its name identifies among the items of one kind and parent.
pub trait Named {
    /// Returns the name.
    fn name(&self) -> &str;
}

/// Items of one kind and parent, in the order of the canonical form. No two
/// have the same name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Items<T>(Vec<T>);

impl<T: Named> Items<T> {
    /// Collects items; `None` when two have the same name.
    pub fn new(items: Vec<T>) -> Option<Self> {
        let mut names: Vec<&str> = items.iter().map(Named::name).collect();
        names.sort_unstable();
        let is_unique = names.windows(2).all(|pair| pair[0] != pair[1]);
        is_unique.then_some(Self(items))
    }

    /// Returns the item `name`.
    pub fn get(&self, name: &str) -> Option<&T> {
        self.0.iter().find(|item| item.name() == name)
    }

    /// Returns the item `name` for a change that keeps the name.
    pub(crate) fn get_mut(&mut self, name: &str) -> Option<&mut T> {
        self.0.iter_mut().find(|item| item.name() == name)
    }
}

impl<T> Items<T> {
    /// Returns the items in their order.
    pub fn iter(&self) -> slice::Iter<'_, T> {
        self.0.iter()
    }

    /// Returns the items in their order.
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    /// Returns the items for changes that keep their names.
    pub(crate) fn iter_mut(&mut self) -> slice::IterMut<'_, T> {
        self.0.iter_mut()
    }

    /// Removes the items for which `is_kept` returns false.
    pub(crate) fn retain(&mut self, is_kept: impl FnMut(&T) -> bool) {
        self.0.retain(is_kept);
    }

    /// Returns the items in their order.
    pub(crate) fn into_vec(self) -> Vec<T> {
        self.0
    }

    /// Returns the number of items.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns whether there is no item.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<T> Default for Items<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'a, T> IntoIterator for &'a Items<T> {
    type Item = &'a T;
    type IntoIter = slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Implements [`Named`] for types with a field `name`.
macro_rules! named {
    ($($type:ty),+) => {
        $(impl $crate::model::Named for $type {
            fn name(&self) -> &str {
                &self.name.value
            }
        })+
    };
}
pub(super) use named;
