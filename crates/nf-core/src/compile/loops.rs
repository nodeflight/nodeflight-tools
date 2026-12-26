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

//! Loops of a directed graph.

/// Returns the number of the strongly connected component of each node: two
/// nodes have the same number when each one reaches the other. `edges` holds
/// the targets of the edges from each node.
///
/// Kosaraju's algorithm: the nodes, last finished first, each collect the
/// nodes that reach them and have no component yet.
pub(super) fn components(edges: &[Vec<usize>]) -> Vec<usize> {
    let mut reversed = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for to in targets {
            reversed[*to].push(from);
        }
    }
    let mut components: Vec<Option<usize>> = vec![None; edges.len()];
    for root in finished(edges).into_iter().rev() {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if components[node].is_none() {
                components[node] = Some(root);
                stack.extend(&reversed[node]);
            }
        }
    }
    // Every node is in the list, so every one has a component.
    components.into_iter().flatten().collect()
}

/// Returns the nodes in the order in which a depth-first search leaves them.
fn finished(edges: &[Vec<usize>]) -> Vec<usize> {
    let mut is_seen = vec![false; edges.len()];
    let mut finished = Vec::new();
    for root in 0..edges.len() {
        if is_seen[root] {
            continue;
        }
        is_seen[root] = true;
        // Nodes on the path, each with the number of its edges followed.
        let mut path = vec![(root, 0)];
        while let Some((node, next)) = path.last_mut() {
            if let Some(target) = edges[*node].get(*next) {
                *next += 1;
                if !is_seen[*target] {
                    is_seen[*target] = true;
                    path.push((*target, 0));
                }
            } else {
                finished.push(*node);
                path.pop();
            }
        }
    }
    finished
}

#[cfg(test)]
mod tests {
    use super::components;

    #[test]
    fn nodes_of_a_loop_share_a_component() {
        // 0 -> 1 -> 2 -> 0, 2 -> 3, 3 -> 4 -> 3, 5 -> 5, 6 -> 0.
        let edges = [
            vec![1],
            vec![2],
            vec![0, 3],
            vec![4],
            vec![3],
            vec![5],
            vec![0],
        ];
        let found = components(&edges);
        let same = |a: usize, b: usize| found[a] == found[b];
        assert!(same(0, 1) && same(1, 2) && same(3, 4));
        assert!(!same(2, 3) && !same(5, 0) && !same(6, 0));
        assert_eq!(components(&[]), [0; 0]);
    }
}
