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

//! Checks of a load against the modules and peripherals of a firmware.

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::{Shown, Span};

use super::Version;
use super::fault::{Fault, FaultKind};
use super::instruction::{Instruction, Keyword, bool, float, int};
use super::parser::{Statement, Word};
use crate::catalog::{
    ArgumentKind, Bounds, Catalog, Constant, Demand, Direction, Instance, LinkType, Mismatch,
    Module, Modules, Number, PeripheralFilter, Resource, Usage, ValueType,
};

/// Names that the lines of a load define, with the first definition.
#[derive(Debug, Default)]
pub(super) struct Names {
    pub(super) schedules: BTreeSet<String>,
    /// With the type; `None` for a parameter whose type is not known.
    pub(super) vars: BTreeMap<String, Option<ValueType>>,
}

impl Names {
    /// Adds the parameter of a `var` line, valid or not.
    pub(super) fn add_var(&mut self, statement: &Statement) {
        let [name, rest @ ..] = &statement.arguments[..] else {
            return;
        };
        let value_type = rest.first().and_then(|word| ValueType::parse(&word.value));
        let known = self.vars.entry(name.value.clone()).or_insert(value_type);
        // Of two lines with different types, either may be the mistake.
        if *known != value_type {
            *known = None;
        }
    }
}

/// State of a load that depends on the catalog.
///
/// A mistake can hide a definition. A name that such a line may have defined
/// is not reported as unknown.
#[derive(Debug)]
pub(super) struct Semantics<'c> {
    catalog: &'c Catalog,
    /// Whether the firmware refuses a module in a schedule of an earlier stage.
    confines_stages: bool,
    /// Peripherals by tag.
    peripherals: BTreeMap<String, Peripheral<'c>>,
    /// Instances with outputs, by name.
    sources: BTreeMap<String, Source<'c>>,
    /// What the modules use.
    claims: Claims<'c>,
    /// Schedules that a module drives, each with the schedule that it follows; `None` with
    /// another source. They never form a circle, as the line that closes one is rejected.
    driven: BTreeMap<String, Option<String>>,
    /// Words of rejected lines, any of which may be a schedule that the line
    /// was to drive.
    maybe_driven: BTreeSet<String>,
    /// Names that a rejected line may have defined.
    maybe_defined: BTreeSet<(Namespace, String)>,
    /// Whether a file of the load is not read, which may define any name.
    is_incomplete: bool,
    /// Links that the open stage requests.
    links: Vec<Link>,
    /// Schedules that the open stage defines.
    schedules: Vec<(String, Span)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Namespace {
    Peripheral,
    Instance,
    Schedule,
    Var,
}

/// Meaning of a peripheral tag.
#[derive(Debug, Clone)]
enum Peripheral<'c> {
    Known {
        /// Name of the instance in the firmware, such as `uart3`.
        name: &'c str,
        instance: &'c Instance,
        resources: Vec<&'c str>,
    },
    /// The line has an error, or the catalog has no peripherals.
    Unknown,
}

/// Outputs of an instance.
#[derive(Debug, Clone, Copy)]
enum Source<'c> {
    Known(&'c Module),
    /// The line has an error that hides the module type.
    Unknown,
}

/// Request for an output.
#[derive(Debug)]
struct Link {
    instance: String,
    output: String,
    link_type: LinkType,
    span: Span,
}

/// Parts of the chip that modules use, each by one argument.
#[derive(Debug, Default)]
struct Claims<'c> {
    instances: BTreeSet<&'c str>,
    /// Resources of the instances.
    resources: BTreeSet<&'c str>,
    /// Instances with what the modules ask of shared hardware, each with a text for an
    /// error.
    usages: Vec<(Usage<'c>, String)>,
}

/// Effects of a valid `mod` line.
#[derive(Default)]
struct Effects<'c> {
    claims: Claims<'c>,
    driven: BTreeMap<String, Option<String>>,
    links: Vec<Link>,
    /// Constant outside the range of its description. The firmware does not
    /// know the range and accepts the line.
    out_of_range: Option<Fault>,
}

impl<'c> Semantics<'c> {
    pub(super) fn new(catalog: &'c Catalog) -> Self {
        Self {
            catalog,
            confines_stages: catalog.modules().is_some_and(Modules::confines_stages),
            peripherals: BTreeMap::new(),
            sources: BTreeMap::new(),
            claims: Claims::default(),
            driven: BTreeMap::new(),
            maybe_driven: BTreeSet::new(),
            maybe_defined: BTreeSet::new(),
            is_incomplete: false,
            links: Vec::new(),
            schedules: Vec::new(),
        }
    }

    /// Checks the version of a `begin` line.
    pub(super) fn check_version(&self, word: &Word, version: Version) -> Result<(), Fault> {
        match self.catalog.format_version() {
            Some(firmware) if !firmware.accepts(version) => {
                Err(word.fault(|found| FaultKind::UnsupportedVersion { found, firmware }))
            }
            _ => Ok(()),
        }
    }

    /// Notes that a file of the load is not read.
    pub(super) fn skip_file(&mut self) {
        self.is_incomplete = true;
    }

    /// Checks a line that is valid without the catalog, and applies it.
    /// `names` holds the definitions of the lines before. Returns the error of
    /// a line that the loader accepts, if any.
    pub(super) fn line(
        &mut self,
        statement: &Statement,
        instruction: Instruction<'_>,
        names: &Names,
    ) -> Result<Option<Fault>, Fault> {
        match instruction {
            Instruction::Per {
                tag,
                peripheral,
                resources,
            } => {
                let peripheral = self.peripheral(statement, peripheral, resources)?;
                self.peripherals.insert(tag.value.clone(), peripheral);
                Ok(None)
            }
            Instruction::Mod {
                name,
                module,
                arguments,
            } => self.module(statement, name, module, arguments, names),
            Instruction::Sch { name, .. } => {
                self.schedules.push((name.value.clone(), name.span));
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Returns the finding of a `mod` line, valid or not, whose module has a
    /// warning.
    pub(super) fn warning(&self, statement: &Statement) -> Option<Fault> {
        let [name, module, ..] = &statement.arguments[..] else {
            return None;
        };
        if statement.keyword() != Ok(Keyword::Mod) {
            return None;
        }
        let module = self.catalog.modules()?.get(&module.value)?;
        Some(Fault {
            kind: FaultKind::ModuleWarning(module.finding(&name.value)?),
            span: statement.name.span,
        })
    }

    /// Notes what a rejected line may have defined.
    pub(super) fn rejected(&mut self, statement: &Statement, is_in_stage: bool) {
        let keyword = statement.keyword().ok();
        let first = statement.arguments.first().map(|word| word.value.clone());
        let words = statement.arguments.iter().map(|word| word.value.clone());
        let mut define = |namespaces: &[Namespace]| {
            let names = namespaces
                .iter()
                .filter_map(|space| Some((*space, first.clone()?)));
            self.maybe_defined.extend(names);
        };
        match keyword {
            Some(Keyword::Per) if is_in_stage => {
                if let Some(tag) = first {
                    self.peripherals.insert(tag, Peripheral::Unknown);
                }
            }
            Some(Keyword::Per) => define(&[Namespace::Peripheral]),
            Some(Keyword::Sch) => define(&[Namespace::Schedule]),
            Some(Keyword::Var) => define(&[Namespace::Var]),
            Some(Keyword::Mod) => {
                self.maybe_driven.extend(words);
                let module = statement.arguments.get(1);
                let source = module.and_then(|word| self.catalog.modules()?.get(&word.value));
                let source = source.map_or(Source::Unknown, Source::Known);
                if let Some(name) = first {
                    self.add_source(name, source);
                }
            }
            Some(Keyword::Inc) => self.skip_file(),
            Some(Keyword::Begin | Keyword::End) => {}
            None => {
                define(&[
                    Namespace::Peripheral,
                    Namespace::Instance,
                    Namespace::Schedule,
                    Namespace::Var,
                ]);
                self.maybe_driven.extend(words);
            }
        }
    }

    /// Checks the links and the schedules of the stage that ends.
    pub(super) fn end_stage(&mut self, faults: &mut Vec<Fault>) {
        let links = std::mem::take(&mut self.links);
        let schedules = std::mem::take(&mut self.schedules);
        if self.catalog.modules().is_none() {
            return;
        }
        faults.extend(links.iter().filter_map(|link| self.resolve(link).err()));
        for (name, span) in schedules {
            if !self.driven.contains_key(&name) && !self.maybe_driven.contains(&name) {
                faults.push(Fault {
                    kind: FaultKind::NoPeriod(name),
                    span,
                });
            }
        }
    }

    /// Drops the requests of a stage without an `end` line.
    pub(super) fn drop_stage(&mut self) {
        self.links.clear();
        self.schedules.clear();
    }

    fn may_exist(&self, space: Namespace, name: &str) -> bool {
        self.is_incomplete || self.maybe_defined.contains(&(space, name.to_owned()))
    }

    fn peripheral(
        &self,
        statement: &Statement,
        name: &Word,
        resources: &[Word],
    ) -> Result<Peripheral<'c>, Fault> {
        let Some(hardware) = self.catalog.hardware() else {
            return Ok(Peripheral::Unknown);
        };
        let Some((known, instance)) = hardware.named_instance(&name.value) else {
            return Err(name.fault(FaultKind::UnknownPeripheral));
        };
        let slots = instance.slots();
        if slots.len() != resources.len() {
            return Err(statement.arguments_fault(slots.len() + 2));
        }
        let mut claimed = Vec::new();
        for ((_, accepted), word) in slots.zip(resources) {
            match accepted.iter().find(|r| r.is_named(&word.value)) {
                Some(Resource::Claimed(resource)) => claimed.push(resource.as_str()),
                Some(Resource::None(_)) => {}
                None => return Err(word.fault(FaultKind::BadResource)),
            }
        }
        Ok(Peripheral::Known {
            name: known,
            instance,
            resources: claimed,
        })
    }

    fn module(
        &mut self,
        statement: &Statement,
        name: Option<&Word>,
        module_type: &Word,
        arguments: &[Word],
        names: &Names,
    ) -> Result<Option<Fault>, Fault> {
        let Some(modules) = self.catalog.modules() else {
            return Ok(None);
        };
        let Some(module) = modules.get(&module_type.value) else {
            return Err(module_type.fault(FaultKind::UnknownModule));
        };
        let least = module.least_words();
        let is_missing = arguments.len() < least;
        if is_missing || arguments.len() > least && module.list().is_none() {
            return Err(statement.arguments_fault(least + 2));
        }
        let effects = self.effects(name, module, arguments, names)?;
        self.claims.instances.extend(effects.claims.instances);
        self.claims.resources.extend(effects.claims.resources);
        self.claims.usages.extend(effects.claims.usages);
        self.driven.extend(effects.driven);
        self.links.extend(effects.links);
        if let Some(name) = name {
            self.add_source(name.value.clone(), Source::Known(module));
        }
        Ok(effects.out_of_range)
    }

    /// Checks the arguments in the order of the loader, then what the module
    /// checks when it starts.
    fn effects(
        &self,
        name: Option<&Word>,
        module: &'c Module,
        words: &[Word],
        names: &Names,
    ) -> Result<Effects<'c>, Fault> {
        let mut effects = Effects::default();
        let given = || {
            let words = words.iter().enumerate();
            let pairs = words.filter_map(|(index, word)| Some((module.argument_at(index)?, word)));
            pairs.filter(|(argument, word)| !(argument.kind.is_optional() && word.value == "-"))
        };
        for (argument, word) in given() {
            match &argument.kind {
                ArgumentKind::Peripheral { request, .. } => {
                    self.claim(word, request.filter(), &mut effects.claims)?;
                }
                ArgumentKind::Schedule { .. } => {
                    let is_known = names.schedules.contains(&word.value);
                    if !is_known && !self.may_exist(Namespace::Schedule, &word.value) {
                        return Err(word.fault(FaultKind::UnknownSchedule));
                    }
                    let is_own = self.schedules.iter().any(|(name, _)| *name == word.value);
                    let is_confined = self.confines_stages && !argument.kind.takes_any_stage();
                    if is_confined && is_known && !is_own {
                        return Err(word.fault(FaultKind::ScheduleOfOtherStage));
                    }
                }
                ArgumentKind::Const(constant) => {
                    let fault = check_constant(&argument.name, constant, word)?;
                    effects.out_of_range = effects.out_of_range.or(fault);
                }
                ArgumentKind::Link { .. }
                | ArgumentKind::Text { .. }
                | ArgumentKind::Instance { .. } => {}
            }
        }
        let followed = module.divider().and_then(|own| words.get(own.source));
        for (argument, word) in given() {
            if argument.kind.direction() == Some(Direction::Out) {
                if followed.is_some_and(|followed| self.follows(&followed.value, &word.value)) {
                    return Err(word.fault(FaultKind::ScheduleFollowsItself));
                }
                let driven = [&self.driven, &effects.driven];
                if driven.iter().any(|own| own.contains_key(&word.value)) {
                    return Err(word.fault(FaultKind::ScheduleHasSource));
                }
                let followed = followed.map(|word| word.value.clone());
                effects.driven.insert(word.value.clone(), followed);
            }
        }
        if let Some(name) = name
            && !module.outputs.is_empty()
            && self.sources.contains_key(&name.value)
        {
            return Err(name.fault(FaultKind::DuplicateSource));
        }
        for (argument, word) in given() {
            if let ArgumentKind::Link { signal, .. } = &argument.kind {
                let link = self.link(word, signal.link_type(), names)?;
                effects.links.extend(link);
            }
        }
        for (argument, word) in given() {
            if let ArgumentKind::Peripheral { request, .. } = &argument.kind {
                let demand = Demand::of(request, |name| {
                    let mut names = module.arguments.iter();
                    let index = names.position(|argument| argument.name == name)?;
                    words.get(index)?.value.parse().ok()
                });
                self.share(name, word, demand, &mut effects.claims)?;
            }
        }
        Ok(effects)
    }

    /// Returns whether `schedule` is `other`, or follows it directly or through others.
    fn follows(&self, schedule: &str, other: &str) -> bool {
        let next = |name: &&str| self.driven.get(*name)?.as_deref();
        std::iter::successors(Some(schedule), next).any(|name| name == other)
    }

    /// Checks what the instance `name` asks of the hardware that the peripheral `tag`
    /// shares, and adds it to `claims`, the ones of the line so far.
    fn share(
        &self,
        name: Option<&Word>,
        tag: &Word,
        demand: Demand,
        claims: &mut Claims<'c>,
    ) -> Result<(), Fault> {
        let Some(Peripheral::Known {
            name: peripheral,
            instance,
            ..
        }) = self.peripherals.get(&tag.value)
        else {
            return Ok(());
        };
        let usage = Usage::new(peripheral, instance, demand);
        let user = name.map_or(&tag.value, |name| &name.value);
        let own = format!("{} on {peripheral}", Shown(user));
        let others = self.claims.usages.iter().chain(&claims.usages);
        let others = others.map(|(usage, holder)| (*usage, holder));
        if let Some(reason) = Mismatch::find(&usage, others) {
            return Err(tag.fault(|_| FaultKind::SharedHardware(reason.headline(&own))));
        }
        claims.usages.push((usage, own));
        Ok(())
    }

    /// Checks the tag of a peripheral argument and adds its instance and its
    /// resources to `claims`, the ones of the line so far.
    fn claim(
        &self,
        tag: &Word,
        accepts: PeripheralFilter,
        claims: &mut Claims<'c>,
    ) -> Result<(), Fault> {
        let (name, instance, resources) = match self.peripherals.get(&tag.value) {
            Some(Peripheral::Known {
                name,
                instance,
                resources,
            }) => (*name, instance, resources),
            Some(Peripheral::Unknown) => return Ok(()),
            None if self.may_exist(Namespace::Peripheral, &tag.value) => return Ok(()),
            None => return Err(tag.fault(FaultKind::UnknownTag)),
        };
        if !accepts.accepts(instance.peripheral_type().interface) {
            return Err(tag.fault(|_| FaultKind::PeripheralType(name.to_owned())));
        }
        if self.claims.instances.contains(name) || !claims.instances.insert(name) {
            return Err(tag.fault(|_| FaultKind::PeripheralBusy(name.to_owned())));
        }
        for resource in resources {
            if self.claims.resources.contains(resource) || !claims.resources.insert(resource) {
                return Err(tag.fault(|_| FaultKind::ResourceBusy((*resource).to_owned())));
            }
        }
        Ok(())
    }

    /// Checks a link word. Returns the request for an output; a parameter
    /// resolves at once.
    fn link(&self, word: &Word, link_type: LinkType, names: &Names) -> Result<Option<Link>, Fault> {
        if let Some(name) = word.value.strip_prefix('@') {
            return match names.vars.get(name) {
                Some(Some(found)) if link_type != (*found).into() => {
                    Err(word.fault(|link| link_fault(link, link_type, (*found).into())))
                }
                Some(_) => Ok(None),
                None if self.may_exist(Namespace::Var, name) => Ok(None),
                None => Err(word.fault(FaultKind::UnknownLink)),
            };
        }
        match word.value.split_once('.') {
            Some((instance, output)) if !instance.is_empty() && !output.is_empty() => {
                Ok(Some(Link {
                    instance: instance.to_owned(),
                    output: output.to_owned(),
                    link_type,
                    span: word.span,
                }))
            }
            _ => Err(word.fault(FaultKind::BadLinkName)),
        }
    }

    fn resolve(&self, link: &Link) -> Result<(), Fault> {
        let fault = |kind| {
            Err(Fault {
                kind,
                span: link.span,
            })
        };
        let name = || format!("{}.{}", link.instance, link.output);
        let module = match self.sources.get(&link.instance) {
            Some(Source::Known(module)) => module,
            Some(Source::Unknown) => return Ok(()),
            None if self.may_exist(Namespace::Instance, &link.instance) => return Ok(()),
            None => return fault(FaultKind::UnknownLink(name())),
        };
        match module.outputs.iter().find(|o| o.name == link.output) {
            Some(output) => match output.signal.link_type() {
                found if found == link.link_type => Ok(()),
                found => fault(link_fault(name(), link.link_type, found)),
            },
            None => fault(FaultKind::UnknownLink(name())),
        }
    }

    /// Adds an instance. After two lines for a name, only the outputs that
    /// both have are certain.
    fn add_source(&mut self, name: String, source: Source<'c>) {
        // The firmware registers the names of instances with outputs only.
        if name == "-" || matches!(source, Source::Known(module) if module.outputs.is_empty()) {
            return;
        }
        let is_same = |other: &Source<'_>| match (other, &source) {
            (Source::Known(a), Source::Known(b)) => a.name == b.name,
            _ => false,
        };
        let known = self.sources.get(&name);
        let source = if known.is_none_or(is_same) {
            source
        } else {
            Source::Unknown
        };
        self.sources.insert(name, source);
    }
}

/// Builds the error of a link of the type `found` to an argument of the type
/// `expected`.
fn link_fault(link: String, expected: LinkType, found: LinkType) -> FaultKind {
    match expected.converter(found) {
        Some(module) => FaultKind::MissingConverter { link, module },
        None => FaultKind::LinkType(link),
    }
}

/// Checks a constant. Returns the error of a value outside its range.
fn check_constant(
    argument: &str,
    constant: &Constant,
    word: &Word,
) -> Result<Option<Fault>, Fault> {
    fn within<T: Number>(
        argument: &str,
        range: &Bounds<T>,
        value: T,
        word: &Word,
    ) -> Option<Fault> {
        let fault = || {
            word.fault(|value| FaultKind::ConstantRange {
                value,
                argument: argument.to_owned(),
                range: range.to_string(),
            })
        };
        (!range.contains(value)).then(fault)
    }
    Ok(match constant {
        Constant::Float { numeric, .. } => within(argument, &numeric.range, float(word)?, word),
        Constant::Int { numeric, .. } => within(argument, &numeric.range, int(word)?, word),
        Constant::Bool { .. } => {
            bool(word)?;
            None
        }
    })
}
