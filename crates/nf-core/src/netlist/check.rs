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

//! Rules across the lines and files of a load.

use std::collections::BTreeSet;

use nf_kdl::Span;

use super::MAX_VARS;
use super::fault::{Fault, FaultKind};
use super::instruction::{Instruction, Keyword};
use super::parser::{Content, Line, Netlist, Statement, Word};
use super::semantics::{Names, Semantics};
use crate::catalog::Catalog;

/// Position of the checker relative to the stages.
#[derive(Debug, Default)]
enum Stage {
    #[default]
    Outside,
    Open {
        name: String,
        /// Of the word `begin`.
        begin: Span,
    },
    /// Stage after a `begin` line without a name, which is an error: its
    /// `end` line has nothing to match.
    Unnamed,
}

/// State of a load that the checks of a line depend on.
///
/// A rejected line stops the loader. The checker goes on as if the line had
/// opened, closed or defined what it names, so that one mistake gives one
/// error.
#[derive(Debug, Default)]
pub(super) struct Checker<'c> {
    stage: Stage,
    stages: BTreeSet<String>,
    names: Names,
    /// `None` without a catalog.
    semantics: Option<Semantics<'c>>,
}

impl<'c> Checker<'c> {
    pub(super) fn new(catalog: Option<&'c Catalog>) -> Self {
        Self {
            semantics: catalog.map(Semantics::new),
            ..Self::default()
        }
    }

    /// Notes that a file of the load is left out. It may define names that
    /// the files after it use.
    pub(super) fn skip_file(&mut self) {
        if let Some(semantics) = &mut self.semantics {
            semantics.skip_file();
        }
    }

    /// Checks the next file of the load. Appends its errors to `faults`, at
    /// most one per line, and its warnings. Passes the path of every valid `inc` line to
    /// `include`, which returns whether the file can be queued.
    pub(super) fn file(
        &mut self,
        netlist: &Netlist,
        faults: &mut Vec<Fault>,
        mut include: impl FnMut(&Word) -> Result<(), Fault>,
    ) {
        for line in netlist.lines() {
            self.line(line, &mut include, faults);
        }
        if let Some(semantics) = &mut self.semantics {
            semantics.drop_stage();
        }
        if let Stage::Open { name, begin } = std::mem::take(&mut self.stage) {
            faults.push(Fault {
                kind: FaultKind::MissingEnd(name),
                span: begin,
            });
        }
    }

    fn line(
        &mut self,
        line: &Line,
        include: &mut impl FnMut(&Word) -> Result<(), Fault>,
        faults: &mut Vec<Fault>,
    ) {
        let Content::Statement(statement) = &line.content else {
            faults.extend(line.fault.clone());
            return;
        };
        let checked = match &line.fault {
            Some(fault) => Err(fault.clone()),
            None => self.check(statement),
        };
        let checked = checked.and_then(|instruction| {
            if let Instruction::Inc { path } = instruction {
                include(path)?;
            }
            match &mut self.semantics {
                Some(semantics) => semantics.line(statement, instruction, &self.names),
                None => Ok(None),
            }
        });
        if let Some(semantics) = &self.semantics {
            faults.extend(semantics.warning(statement));
        }
        let is_in_stage = !matches!(self.stage, Stage::Outside);
        match checked {
            Ok(fault) => faults.extend(fault),
            Err(fault) => {
                // The files of a recursive include are loaded once.
                if let Some(semantics) = &mut self.semantics
                    && !matches!(fault.kind, FaultKind::RecursiveInclude(_))
                {
                    semantics.rejected(statement, is_in_stage);
                }
                faults.push(fault);
            }
        }
        if let Some(semantics) = &mut self.semantics
            && is_in_stage
            && statement.keyword() == Ok(Keyword::End)
        {
            semantics.end_stage(faults);
        }
        self.apply(statement);
    }

    /// Checks a line in the order of the loader.
    fn check<'a>(&self, statement: &'a Statement) -> Result<Instruction<'a>, Fault> {
        let at_name = |kind| Err(statement.name.fault(|_| kind));
        let keyword = statement.keyword()?;
        match (keyword, &self.stage) {
            (Keyword::Begin | Keyword::Inc, Stage::Outside) => {}
            (Keyword::Begin, _) => return at_name(FaultKind::BeginInStage),
            (Keyword::Inc, _) => return at_name(FaultKind::IncInStage),
            (_, Stage::Outside) => return at_name(FaultKind::NotInStage),
            _ => {}
        }
        let instruction = statement.instruction();
        // The loader looks a parameter up before it parses the value.
        if keyword == Keyword::Var
            && let Some(name) = statement.arguments.first()
            && instruction.as_ref().err().is_none_or(is_value_fault)
        {
            if self.names.vars.contains_key(&name.value) {
                return Err(name.fault(FaultKind::DuplicateVar));
            }
            if self.names.vars.len() >= MAX_VARS {
                return at_name(FaultKind::TooManyVars);
            }
        }
        let instruction = instruction?;
        if let (Some(semantics), Instruction::Begin { version, .. }, [_, word]) =
            (&self.semantics, instruction, &statement.arguments[..])
        {
            semantics.check_version(word, version)?;
        }
        match (instruction, &self.stage) {
            (Instruction::Begin { name, .. }, _) if self.stages.contains(&name.value) => {
                Err(name.fault(FaultKind::DuplicateStage))
            }
            (Instruction::Sch { name, .. }, _) if self.names.schedules.contains(&name.value) => {
                Err(name.fault(FaultKind::DuplicateSchedule))
            }
            (Instruction::End { name }, Stage::Open { name: open, .. }) if name.value != *open => {
                Err(name.fault(|found| FaultKind::EndMismatch {
                    found,
                    open: open.clone(),
                }))
            }
            _ => Ok(instruction),
        }
    }

    /// Applies the effect of a line, valid or not.
    fn apply(&mut self, statement: &Statement) {
        let name = statement.arguments.first().map(|word| word.value.clone());
        match statement.keyword() {
            Ok(Keyword::Begin) => {
                self.stages.extend(name.clone());
                self.stage = name.map_or(Stage::Unnamed, |name| Stage::Open {
                    name,
                    begin: statement.name.span,
                });
            }
            Ok(Keyword::End) => self.stage = Stage::Outside,
            // The error of a line outside of a stage is its place, not its name.
            _ if matches!(self.stage, Stage::Outside) => {}
            Ok(Keyword::Sch) => self.names.schedules.extend(name),
            Ok(Keyword::Var) => self.names.add_var(statement),
            Ok(Keyword::Per | Keyword::Mod | Keyword::Inc) | Err(_) => {}
        }
    }
}

/// Returns whether the loader finds the error of a `var` line only when it
/// parses the values.
fn is_value_fault(fault: &Fault) -> bool {
    matches!(
        fault.kind,
        FaultKind::BadFloat(_) | FaultKind::BadInt(_) | FaultKind::BadBool(_) | FaultKind::Range(_)
    )
}
