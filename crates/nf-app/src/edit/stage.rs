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

//! Stages of the netlist.
//!
//! The first stage has no `include` in the file: it takes every block that no
//! other stage names. Without a `stage` node there is one stage with the name
//! of the project. A command sees that stage like any other, and the file gets
//! the nodes that say what the command leaves.
//!
//! When another stage becomes the first one, the former first gets an `include`
//! with its present blocks, and the new one loses its own. So every block keeps
//! its stage, apart from the blocks that the command names.

use std::collections::BTreeSet;

use nf_core::model::{Name, check};
use nf_kdl::Node;

use super::block::include_position;
use super::source::Kind;
use super::{Draft, Outcome, tree};
use crate::command::BlocksOfStage;
use crate::error::Refusal;
use crate::policy::hidden;

/// Returns the name of a `stage` node.
fn name_of(stage: &Node) -> String {
    tree::label(stage).unwrap_or_default()
}

fn position(stages: &[Node], name: &Name) -> Outcome<usize> {
    let found = stages.iter().position(|stage| name_of(stage) == **name);
    found.ok_or_else(|| unknown_stage(name))
}

fn unknown_stage(name: &Name) -> Refusal {
    Refusal::new(format!("Unknown stage {name}"))
}

/// Refuses a name that another stage has, also in another case, since each names
/// a file on a FAT file system.
fn expect_free<'n>(stages: impl IntoIterator<Item = &'n Node>, name: &Name) -> Outcome {
    let mut stages = stages.into_iter();
    if stages.any(|stage| name_of(stage).eq_ignore_ascii_case(name)) {
        return Err(Refusal::new(format!("Duplicate stage {name}")));
    }
    Ok(())
}

fn missing_block(stage: &str) -> Refusal {
    Refusal::new(format!("Missing block in stage {stage}"))
}

/// Returns the `include` node of a stage.
fn include_of(stage: &mut Node) -> Option<&mut Node> {
    if stage.children().is_empty() {
        return None;
    }
    tree::child(stage.children_mut(), "include")
}

/// Returns the blocks that a stage names.
fn included(stage: &Node) -> Vec<Name> {
    let mut children = stage.children().iter();
    let include = children.find(|node| tree::kind(node) == "include");
    let blocks = include.into_iter().flat_map(Node::args);
    let blocks = blocks.filter_map(|block| Name::new(&block.value.as_text()?));
    blocks.collect()
}

/// Checks that `named` has the `present` blocks of a stage and no other.
fn expect_all(present: &[Name], named: &[Name], stage: &Name) -> Outcome {
    if let Some(block) = named.iter().find(|block| !present.contains(block)) {
        let headline = format!("Unexpected block {block} in delete, not in stage {stage}");
        return Err(Refusal::new(headline));
    }
    if let Some(block) = present.iter().find(|block| !named.contains(block)) {
        let headline = format!("Missing block {block} in delete, in stage {stage}");
        return Err(Refusal::new(headline));
    }
    Ok(())
}

/// Names blocks in the `include` of a stage. One that is there stays in its place.
fn include(stage: &mut Node, blocks: &[Name]) -> Outcome {
    if blocks.is_empty() {
        return Ok(());
    }
    if include_of(stage).is_none() {
        stage.children_mut().push(tree::node("include")?);
    }
    if let Some(include) = include_of(stage) {
        for block in blocks {
            if include_position(include, block).is_none() {
                include.push_arg(tree::bare(block));
            }
        }
    }
    Ok(())
}

/// Takes blocks out of every stage except `kept`. A stage that loses its last block
/// goes with it, apart from the first one, which can have none.
fn exclude(stages: &mut Vec<Node>, blocks: &[Name], kept: &Name) {
    let mut index = 0;
    stages.retain_mut(|stage| {
        index += 1;
        let is_kept = name_of(stage) == **kept;
        let Some(include) = include_of(stage).filter(|_| !is_kept) else {
            return true;
        };
        for block in blocks {
            while let Some(at) = include_position(include, block) {
                include.remove_arg(at);
            }
        }
        if include.args().next().is_some() {
            return true;
        }
        // The first stage of a file with an error can have an `include`.
        drop_include(stage);
        index == 1
    });
}

/// Removes the `include` of a stage, whose comments go to the stage.
fn drop_include(stage: &mut Node) {
    let include = include_of(stage).cloned();
    if let Some(include) = include {
        let children = stage.children_mut();
        children.retain(|node| tree::kind(node) != "include");
        stage.remove_empty_block();
        stage.take_comments(&include);
    }
}

impl Draft<'_> {
    pub(super) fn add_stage(
        &mut self,
        name: &Name,
        blocks: &[Name],
        before: Option<&Name>,
    ) -> Outcome {
        let mut stages = self.stages()?;
        expect_free(&stages, name)?;
        self.check_blocks(blocks, "blocks")?;
        let at = match before {
            Some(before) => position(&stages, before)?,
            None => stages.len(),
        };
        let mut added = tree::named("stage", name)?;
        if at == 0 {
            let mut others = self.blocks_of_first()?;
            if others.is_empty() {
                return Err(missing_block(&name_of(&stages[0])));
            }
            others.retain(|block| !blocks.contains(block));
            if others.is_empty() {
                stages.remove(0);
            } else {
                include(&mut stages[0], &others)?;
            }
        } else if blocks.is_empty() {
            return Err(missing_block(name));
        } else {
            include(&mut added, blocks)?;
        }
        stages.insert(at, added);
        exclude(&mut stages, blocks, name);
        let errors = self.project_errors();
        self.set_stages(stages)?;
        self.expect_no_other(&errors)
    }

    /// Removes a stage. Its blocks neither move nor go without a choice.
    pub(super) fn remove_stage(&mut self, name: &Name, choice: Option<&BlocksOfStage>) -> Outcome {
        let mut stages = self.stages()?;
        let at = position(&stages, name)?;
        if self.project().output.stages.is_empty() {
            let headline = format!("Cannot remove stage {name}, only stage");
            return Err(Refusal::new(headline));
        }
        let mut blocks = if at == 0 {
            self.blocks_of_first()?
        } else {
            included(&stages[at])
        };
        // Without a node, the stage with the name of the project is left.
        let project = &self.project().name.value;
        let is_only = stages.len() == 1;
        match choice {
            // The blocks keep their stage.
            None if is_only && name == project => {}
            None if blocks.is_empty() => {}
            None => {
                let headline = format!("Missing target for blocks of stage {name}");
                return Err(Refusal::new(headline));
            }
            Some(BlocksOfStage::Merge(into)) if is_only => {
                if into != project {
                    return Err(unknown_stage(into));
                }
                self.address(&self.project().top.value);
            }
            Some(BlocksOfStage::Merge(into)) => {
                if into == name {
                    let headline = format!("Cannot merge stage {name} into itself");
                    return Err(Refusal::new(headline));
                }
                let target = position(&stages, into)?;
                self.address(&self.project().top.value);
                // The first stage has the blocks that no other one names.
                if target > 0 {
                    include(&mut stages[target], &blocks)?;
                }
            }
            Some(BlocksOfStage::Delete(named)) => {
                // Also an empty list tells which names have a block.
                self.expect_visible_top()?;
                self.address(&self.project().top.value);
                self.check_blocks(named, "delete")?;
                let graph = self.graph(&self.project().top.value)?;
                // A name without a block goes with the node.
                blocks.retain(|block| graph.blocks.get(block).is_some());
                expect_all(&blocks, named, name)?;
                let top = self.project().top.value.to_string();
                for block in named {
                    self.remove_block(&top, block)?;
                }
                stages = self.stages()?;
            }
        }
        // A later stage goes with its last block already.
        stages.retain(|stage| name_of(stage) != **name);
        if at == 0
            && let Some(first) = stages.first_mut()
        {
            drop_include(first);
        }
        let errors = self.project_errors();
        self.set_stages(stages)?;
        self.expect_no_other(&errors)
    }

    pub(super) fn move_stage(&mut self, name: &Name, before: Option<&Name>) -> Outcome {
        let mut stages = self.stages()?;
        let from = position(&stages, name)?;
        let to = match before {
            Some(before) => position(&stages, before)?,
            None => stages.len(),
        };
        let first = name_of(&stages[0]);
        let moved = stages.remove(from);
        // The places after the removed one are one less.
        stages.insert(if to > from { to - 1 } else { to }, moved);
        if name_of(&stages[0]) != first {
            let blocks = self.blocks_of_first()?;
            if blocks.is_empty() {
                return Err(missing_block(&first));
            }
            drop_include(&mut stages[0]);
            let former = stages.iter_mut().find(|stage| name_of(stage) == first);
            former.map_or(Ok(()), |stage| include(stage, &blocks))?;
        }
        self.set_stages(stages)
    }

    pub(super) fn rename_stage(&mut self, name: &Name, to: &Name) -> Outcome {
        let mut stages = self.stages()?;
        let at = position(&stages, name)?;
        if name == to {
            return Ok(());
        }
        let others = stages.iter().enumerate().filter(|(index, _)| *index != at);
        expect_free(others.map(|(_, stage)| stage), to)?;
        // The netlist differs in the name only, so it is enough that there is one.
        let is_compiled = self.function(&|_, text| text.to_owned()).is_ok();
        tree::respell_argument(&mut stages[at], 0, to);
        let errors = self.project_errors();
        self.set_stages(stages)?;
        self.expect_no_other(&errors)?;
        match self.function(&|_, text| text.to_owned()) {
            Err(reason) if is_compiled => {
                let headline = format!("Cannot rename stage {name}, {reason}");
                Err(Refusal::from_project(headline))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn set_block_stage(&mut self, blocks: &[Name], stage: &Name) -> Outcome {
        let mut stages = self.stages()?;
        let at = position(&stages, stage)?;
        self.check_blocks(blocks, "blocks")?;
        if blocks.is_empty() {
            return Err(Refusal::new("Missing block in blocks".to_owned()));
        }
        if at > 0 {
            include(&mut stages[at], blocks)?;
        }
        exclude(&mut stages, blocks, stage);
        self.set_stages(stages)
    }

    /// Returns the `stage` nodes in the order of loading, at least one: without
    /// one in the file, a node for the stage with the name of the project.
    fn stages(&self) -> Outcome<Vec<Node>> {
        // The names of the stages are content of the project file.
        if self.is_hidden(&self.project) {
            return Err(hidden().into());
        }
        self.address(&self.project);
        let source = self.sources.get(&self.project);
        let nodes = source.into_iter().flat_map(|s| s.document.nodes());
        let output = nodes.filter(|node| tree::kind(node) == "output");
        let stages: Vec<Node> = output.flat_map(|node| node.children()).cloned().collect();
        if stages.is_empty() {
            return Ok(vec![tree::named("stage", &self.project().name.value)?]);
        }
        Ok(stages)
    }

    /// Writes the `stage` nodes; none for the one stage with the name of the
    /// project.
    fn set_stages(&mut self, stages: Vec<Node>) -> Outcome {
        let project = self.project();
        let is_implicit = project.output.stages.is_empty()
            && stages.len() == 1
            && name_of(&stages[0]) == *project.name.value;
        let stages = if is_implicit { Vec::new() } else { stages };
        let path = self.project.clone();
        self.edit(&path, |document| {
            let output = tree::child(document.nodes_mut(), "output");
            // An empty block of the file stays when nothing changes.
            if let Some(output) = output.filter(|output| output.children() != stages) {
                *output.children_mut() = stages;
                output.remove_empty_block();
            }
            Ok(())
        })
    }

    /// Returns the errors of the project file, whose rules the typed reader leaves to
    /// the compiler.
    fn project_errors(&self) -> Vec<String> {
        let source = self.sources.get(&self.project);
        let errors = source.map(|source| check(&source.file, Kind::Project.format()));
        let errors = errors.into_iter().flatten();
        errors.map(|error| error.headline).collect()
    }

    /// Refuses a command that gives the project file an error. One of `present` is not
    /// its fault, and other commands mend it.
    fn expect_no_other(&self, present: &[String]) -> Outcome {
        let mut errors = self.project_errors().into_iter();
        let path = &self.project;
        errors
            .find(|error| !present.contains(error))
            .map_or(Ok(()), |reason| {
                Err(Refusal::new(format!("Invalid change of {path}, {reason}")))
            })
    }

    /// Checks blocks of the top graph that a command names in `field`.
    fn check_blocks(&self, blocks: &[Name], field: &str) -> Outcome {
        if blocks.is_empty() {
            return Ok(());
        }
        let top = &self.project().top.value;
        self.expect_visible_top()?;
        self.address(top);
        let graph = self.graph(top)?;
        let mut seen = BTreeSet::new();
        for block in blocks {
            self.block(graph, block)?;
            if !seen.insert(block) {
                return Err(Refusal::new(format!("Duplicate block {block} in {field}")));
            }
        }
        Ok(())
    }

    /// Returns the blocks of the first stage: those that no other one names.
    fn blocks_of_first(&self) -> Outcome<Vec<Name>> {
        // The names would go into the project file, which the client can read.
        self.expect_visible_top()?;
        let project = self.project();
        let blocks = self.graph(&project.top.value)?.blocks.iter();
        let names = blocks.map(|block| &block.name.value);
        let first = project.output.stages.iter().next();
        let first = first.map(|stage| &stage.name.value);
        // The `include` of a first stage is an error, but its blocks are in the stage.
        let names = names.filter(|name| {
            let stage = self.stage_of(name);
            stage.is_none() || stage == first
        });
        Ok(names.cloned().collect())
    }

    /// Refuses a command that depends on the blocks of a hidden top graph.
    fn expect_visible_top(&self) -> Outcome {
        if self.is_hidden(&self.project().top.value) {
            return Err(hidden().into());
        }
        Ok(())
    }
}
