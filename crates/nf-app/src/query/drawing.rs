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

//! Drawing of a graph as SVG.

use nf_core::diagnostic::Diagnostic;
use nf_layout::{Annotations, render_svg};

use super::Query;
use super::sources::Found;
use crate::contents::{self, caution};
use crate::error::Error;
use crate::shown::Scope;
use crate::storage::Storage;

impl<S: Storage> Query<'_, '_, S> {
    /// Draws the graph `reference` as SVG, with `None` for the top graph. A
    /// block whose module or graph is not known has the ports that the graph
    /// shows. The marks of the wires and the rates are those of the compiler,
    /// and left out where [`Graph::computed`](super::graph::Graph::computed) is.
    pub fn drawing(&self, reference: Option<&str>) -> Result<String, Error> {
        let (path, graph) = self.find(reference)?;
        let annotations = match self.computed() {
            None => Annotations::default(),
            Some((top, computed)) if **path == *top => Annotations::of_top(&computed),
            Some((_, computed)) => Annotations::of_instances(&computed, path),
        };
        let sources = &self.sources;
        let caution = |path: &str, graph: &_| caution(sources, path, graph);
        let scope = Scope {
            root: path,
            instance: "",
        };
        let diagram = contents::diagram(sources, path, graph, scope, caution);
        Ok(render_svg(&diagram, &annotations))
    }

    /// Returns the errors of the file of a graph by itself.
    pub fn graph_errors(&self, reference: Option<&str>) -> Result<&[Diagnostic], Error> {
        Ok(match self.look_up(reference)? {
            Found::Graph(..) => &[],
            Found::Invalid(_, errors) => errors,
        })
    }
}
