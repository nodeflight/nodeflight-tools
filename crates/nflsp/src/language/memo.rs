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

//! Values that are computed when they are first needed.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// Values by key. The value of a key is computed once; other threads that need
/// it wait, and those that need another key do not.
#[derive(Debug)]
pub struct Memo<K, V> {
    cells: Mutex<BTreeMap<K, Arc<OnceLock<V>>>>,
}

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self {
            cells: Mutex::default(),
        }
    }
}

impl<K: Ord + Clone, V: Clone> Memo<K, V> {
    /// Returns the value of `key`. `compute` must not need the same key.
    pub fn get(&self, key: &K, compute: impl FnOnce() -> V) -> V {
        let cell = Arc::clone(lock(&self.cells).entry(key.clone()).or_default());
        cell.get_or_init(compute).clone()
    }
}

/// Locks a value whose changes are complete at every point where a thread can
/// panic, so that the panic of another thread does not matter.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
