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

//! Layers of a directed graph that may have loops.

/// Wire between two nodes, given by their indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Edge {
    pub(crate) from: usize,
    pub(crate) to: usize,
}

/// Nodes with their layers.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Layers {
    /// Layer of each node: the number of edges of the longest way to it.
    pub(crate) of: Vec<usize>,
    /// Edges without those of `edges` that close a loop. Each goes to a higher
    /// layer.
    pub(crate) forward: Vec<Edge>,
}

/// Assigns `count` nodes to layers. The result does not depend on the order of
/// `edges`.
///
/// A depth-first search that starts at the nodes without inputs finds the
/// edges that close a loop: those back to a node on the way to them.
pub(crate) fn assign(count: usize, edges: &[Edge]) -> Layers {
    let mut targets = vec![Vec::new(); count];
    let mut has_input = vec![false; count];
    for edge in edges {
        targets[edge.from].push(edge.to);
        has_input[edge.to] = true;
    }
    for list in &mut targets {
        list.sort_unstable();
        list.dedup();
    }

    let mut state = vec![State::New; count];
    let mut finished = Vec::new();
    let mut forward = Vec::new();
    let (inner, sources): (Vec<_>, Vec<_>) = (0..count).partition(|node| has_input[*node]);
    for root in sources.into_iter().chain(inner) {
        if state[root] != State::New {
            continue;
        }
        state[root] = State::OnPath;
        // Nodes of the path, each with the number of its edges followed.
        let mut path = vec![(root, 0)];
        while let Some((from, next)) = path.last_mut() {
            let from = *from;
            let Some(to) = targets[from].get(*next).copied() else {
                state[from] = State::Finished;
                finished.push(from);
                path.pop();
                continue;
            };
            *next += 1;
            if state[to] != State::OnPath {
                forward.push(Edge { from, to });
            }
            if state[to] == State::New {
                state[to] = State::OnPath;
                path.push((to, 0));
            }
        }
    }

    // A node finishes after every node that its forward edges reach.
    forward.sort_unstable();
    let mut of = vec![0; count];
    for from in finished.into_iter().rev() {
        let start = forward.partition_point(|edge| edge.from < from);
        for edge in forward[start..].iter().take_while(|edge| edge.from == from) {
            of[edge.to] = of[edge.to].max(of[from] + 1);
        }
    }
    Layers { of, forward }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    New,
    OnPath,
    Finished,
}

#[cfg(test)]
mod tests {
    use super::{Edge, Layers, assign};

    fn edges(list: &[(usize, usize)]) -> Vec<Edge> {
        list.iter().map(|&(from, to)| Edge { from, to }).collect()
    }

    #[test]
    fn layers_follow_the_longest_way() {
        let layers = assign(5, &edges(&[(0, 1), (1, 2), (0, 2), (2, 3)]));
        assert_eq!(layers.of, [0, 1, 2, 3, 0]);
    }

    #[test]
    fn edges_that_close_a_loop_do_not_count() {
        // 3 feeds the loop 2 -> 1 -> 0 -> 2 at 2.
        let list = [(2, 1), (1, 0), (0, 2), (3, 2), (1, 1)];
        let expected = Layers {
            of: vec![3, 2, 1, 0],
            forward: edges(&[(1, 0), (2, 1), (3, 2)]),
        };
        assert_eq!(assign(4, &edges(&list)), expected);
        let mut reversed = list;
        reversed.reverse();
        assert_eq!(assign(4, &edges(&reversed)), expected);
        // Without a source, the loop starts at its first node.
        assert_eq!(assign(2, &edges(&[(0, 1), (1, 0)])).of, [0, 1]);
    }
}
