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

//! Lines of a netlist with their references resolved.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_core::catalog::{
    Argument as Declaration, ArgumentKind, Constant, Direction, Export, Location, Module, Operand,
};
use nf_core::diagnostic::{Detail, Diagnostic, Severity};
use nf_core::model::{ArgumentValue, Name, Real};
use nf_core::netlist::{Instruction, Loaded, LoadedFile, Statement, VarValue, Word};
use nf_core::{LineIndex, Shown};

/// Directory of the files that the import leaves to the catalog.
const INTERNAL: &str = "/int/";
/// The only file of `/int` that a netlist includes.
const DEFAULTS: &str = "/int/defaults.nfnet";

/// Content of a netlist without the lines of `/int`. References between items
/// are indices in the lists.
#[derive(Debug, Default)]
pub struct Content<'c> {
    /// Name of the stage with the `sch` and `mod` lines.
    pub stage: Option<Item<String>>,
    /// In the order of the file, as all lists.
    pub schedules: Vec<Schedule>,
    pub params: Vec<Param>,
    pub peripherals: Vec<Peripheral>,
    /// Tags of the `per` lines that a later line replaces before a block uses
    /// them. They are not in `peripherals`.
    pub replaced: Vec<Item<String>>,
    pub blocks: Vec<Block<'c>>,
}

/// Value with its place in the netlist.
#[derive(Debug)]
pub struct Item<T> {
    pub value: T,
    pub place: Location,
}

#[derive(Debug)]
pub struct Schedule {
    pub name: Item<String>,
    pub priority: u8,
}

#[derive(Debug)]
pub struct Param {
    pub name: Item<String>,
    pub value: VarValue,
}

/// `per` line. Two may have one tag: a block uses the last one before it.
#[derive(Debug)]
pub struct Peripheral {
    pub tag: Item<String>,
    pub instance: String,
    /// One per slot.
    pub resources: Vec<String>,
}

#[derive(Debug)]
pub struct Block<'c> {
    pub name: BlockName,
    pub module: &'c Module,
    /// One per argument of the module.
    pub arguments: Vec<Item<Value>>,
}

#[derive(Debug)]
pub enum BlockName {
    Given(Item<String>),
    /// `-`, at this place.
    None(Location),
}

/// Value of an argument.
#[derive(Debug)]
pub enum Value {
    LeftOut,
    Schedule(usize),
    /// Tag of a `per` line of the defaults of the board.
    Board(String),
    Peripheral(usize),
    /// Constant or string.
    Constant(ArgumentValue),
    /// Name of a block.
    Block(usize),
    Output {
        block: usize,
        output: String,
    },
    Param(usize),
}

impl BlockName {
    pub fn place(&self) -> &Location {
        match self {
            Self::Given(name) => &name.place,
            Self::None(place) => place,
        }
    }
}

impl<'c> Block<'c> {
    /// Returns the words with their arguments. The links of a list get the names of new
    /// inputs, in the order of the words.
    pub fn arguments(&self) -> impl Iterator<Item = (Operand<'c>, &Item<Value>)> {
        let (module, mut names) = (self.module, Vec::new());
        let words = self.arguments.iter().enumerate();
        words.filter_map(move |(index, item)| {
            let argument = module.argument_at(index)?;
            let name = match argument.kind.least() {
                None => &argument.name,
                Some(_) => module.free_input(names.iter().copied())?,
            };
            names.push(name);
            Some((Operand { name, argument }, item))
        })
    }

    /// Returns the schedules of the arguments with a direction.
    pub fn schedules(&self, direction: Direction) -> impl Iterator<Item = usize> {
        self.arguments()
            .filter_map(move |(own, item)| match (&own.argument.kind, &item.value) {
                (ArgumentKind::Schedule { port, .. }, Value::Schedule(schedule))
                    if port.direction() == direction =>
                {
                    Some(*schedule)
                }
                _ => None,
            })
    }
}

/// Reads the files of a load that has no error with `catalog`.
pub fn read<'c>(loaded: &Loaded, catalog: &'c Export) -> Result<Content<'c>, Vec<Diagnostic>> {
    let mut reader = Reader {
        catalog,
        names: Names::default(),
        content: Content::default(),
        errors: Vec::new(),
    };
    let files = loaded.files();
    reader.instances(files);
    for file in files {
        if is_internal(file) {
            reader.board(file);
        } else {
            reader.file(file);
        }
    }
    if reader.errors.is_empty() {
        let mut content = reader.content;
        content.drop_replaced();
        Ok(content)
    } else {
        Err(reader.errors)
    }
}

impl Content<'_> {
    /// Moves the peripherals that a later line replaces before a block uses
    /// them to `replaced`.
    fn drop_replaced(&mut self) {
        let mut is_kept = vec![false; self.peripherals.len()];
        for item in self.blocks.iter().flat_map(|block| &block.arguments) {
            if let Value::Peripheral(index) = item.value {
                is_kept[index] = true;
            }
        }
        let mut tags = BTreeSet::new();
        for (index, item) in self.peripherals.iter().enumerate().rev() {
            // The last line of a tag stays, used or not.
            is_kept[index] |= tags.insert(item.tag.value.clone());
        }
        let mut indices = Vec::new();
        for (item, is_kept) in std::mem::take(&mut self.peripherals)
            .into_iter()
            .zip(is_kept)
        {
            indices.push(self.peripherals.len());
            if is_kept {
                self.peripherals.push(item);
            } else {
                self.replaced.push(item.tag);
            }
        }
        for item in self
            .blocks
            .iter_mut()
            .flat_map(|block| &mut block.arguments)
        {
            if let Value::Peripheral(index) = &mut item.value {
                *index = indices[*index];
            }
        }
    }
}

fn is_internal(file: &LoadedFile) -> bool {
    let path = file.device_path.as_deref();
    path.is_some_and(|path| path.starts_with(INTERNAL))
}

/// Meaning of a tag at a place of the load.
#[derive(Debug, Clone, Copy)]
enum Tag {
    Board,
    Own(usize),
}

/// Items by the names of the netlist.
#[derive(Debug, Default)]
struct Names {
    schedules: BTreeMap<String, usize>,
    params: BTreeMap<String, usize>,
    tags: BTreeMap<String, Tag>,
    /// Blocks that other lines name: those with outputs, and those of a module that a string
    /// argument names.
    blocks: BTreeMap<String, usize>,
}

struct Reader<'c> {
    catalog: &'c Export,
    names: Names,
    content: Content<'c>,
    errors: Vec<Diagnostic>,
}

/// File with what converts a word to an item.
struct Text<'f> {
    path: Arc<str>,
    lines: LineIndex<'f>,
}

impl<'f> Text<'f> {
    fn new(file: &'f LoadedFile) -> Self {
        Self {
            path: Arc::from(file.name.as_str()),
            lines: LineIndex::new(file.netlist.source()),
        }
    }

    fn place(&self, word: &Word) -> Location {
        Location {
            path: Arc::clone(&self.path),
            position: self.lines.position(word.span.start),
        }
    }

    fn item(&self, word: &Word) -> Item<String> {
        Item {
            value: word.value.clone(),
            place: self.place(word),
        }
    }
}

impl<'c> Reader<'c> {
    fn error(&mut self, place: &Location, code: &'static str, headline: String) {
        self.errors
            .push(diagnostic(place, Severity::Error, code, headline));
    }

    /// Notes the blocks that other lines can name: a link may come before its block.
    fn instances(&mut self, files: &[LoadedFile]) {
        let files = files.iter().filter(|file| !is_internal(file));
        let statements = files.flat_map(|file| file.netlist.statements());
        let blocks = statements.filter_map(|statement| match statement.instruction() {
            Ok(Instruction::Mod { name, module, .. }) => Some((name, module)),
            _ => None,
        });
        for (index, (name, module)) in blocks.enumerate() {
            let module = self.catalog.modules.get(&module.value);
            if let Some(name) = name
                && module.is_some_and(|module| {
                    let mut naming = self.catalog.modules.naming(&module.name);
                    !module.outputs.is_empty() || naming.next().is_some()
                })
            {
                self.names.blocks.insert(name.value.clone(), index);
            }
        }
    }

    /// Reports a name of the catalog that no project file can have, since KDL
    /// reserves it or it is too long.
    fn check_names<'n>(&mut self, place: &Location, names: impl IntoIterator<Item = &'n str>) {
        let mut names = names.into_iter();
        if let Some(name) = names.find(|name| Name::new(name).is_none()) {
            let headline = format!("Unsupported name {} of catalog", Shown(name));
            self.error(place, "import error", headline);
        }
    }

    /// Reads the tags of a file of `/int`.
    fn board(&mut self, file: &LoadedFile) {
        for statement in file.netlist.statements() {
            if let Ok(Instruction::Per { tag, .. }) = statement.instruction() {
                self.names.tags.insert(tag.value.clone(), Tag::Board);
            }
        }
    }

    fn file(&mut self, file: &LoadedFile) {
        let text = Text::new(file);
        // Name of the open stage, until it is the one with the blocks.
        let mut open: Option<&Word> = None;
        for statement in file.netlist.statements() {
            let Ok(instruction) = statement.instruction() else {
                continue;
            };
            if matches!(
                instruction,
                Instruction::Sch { .. } | Instruction::Mod { .. }
            ) && let Some(name) = open.take()
            {
                self.stage(text.item(name));
            }
            match instruction {
                Instruction::Begin { name, .. } => open = Some(name),
                Instruction::End { .. } => open = None,
                Instruction::Inc { path } => {
                    if path.value.starts_with(INTERNAL) && path.value != DEFAULTS {
                        let headline = format!("Unsupported inc {}", Shown(&path.value));
                        self.error(&text.place(path), "import error", headline);
                    }
                }
                Instruction::Sch { name, priority } => {
                    let index = self.content.schedules.len();
                    self.names.schedules.insert(name.value.clone(), index);
                    let name = text.item(name);
                    self.content.schedules.push(Schedule { name, priority });
                }
                Instruction::Var { name, value } => {
                    let index = self.content.params.len();
                    self.names.params.insert(name.value.clone(), index);
                    let name = text.item(name);
                    self.content.params.push(Param { name, value });
                }
                Instruction::Per {
                    tag,
                    peripheral,
                    resources,
                } => {
                    if let Some(instance) = self.catalog.hardware.instance(&peripheral.value) {
                        let slots = instance.slots().map(|(slot, _)| slot.name.as_str());
                        let words = resources.iter().map(|word| word.value.as_str());
                        let names = [peripheral.value.as_str()].into_iter();
                        self.check_names(&text.place(peripheral), names.chain(slots).chain(words));
                    }
                    let index = self.content.peripherals.len();
                    self.names.tags.insert(tag.value.clone(), Tag::Own(index));
                    self.content.peripherals.push(Peripheral {
                        tag: text.item(tag),
                        instance: peripheral.value.clone(),
                        resources: resources.iter().map(|word| word.value.clone()).collect(),
                    });
                }
                Instruction::Mod {
                    name,
                    module,
                    arguments,
                } => self.block(&text, statement, name, module, arguments),
            }
        }
    }

    /// Notes a stage with blocks. The compiler writes one, and joining two
    /// would change what keeps running when one fails.
    fn stage(&mut self, name: Item<String>) {
        match &self.content.stage {
            Some(first) => {
                let (found, first) = (Shown(&name.value), Shown(&first.value));
                let headline = format!("Unsupported stage {found}, blocks also in {first}");
                self.error(&name.place, "stage error", headline);
            }
            None => self.content.stage = Some(name),
        }
    }

    fn block(
        &mut self,
        text: &Text<'_>,
        statement: &Statement,
        name: Option<&Word>,
        module_type: &Word,
        words: &[Word],
    ) {
        // The netlist has been checked with the catalog.
        let Some(module) = self.catalog.modules.get(&module_type.value) else {
            return;
        };
        let own = module.arguments.iter().map(|a| a.name.as_str());
        let own = own.chain(module.outputs.iter().map(|o| o.name.as_str()));
        self.check_names(
            &text.place(module_type),
            [module.name.as_str()].into_iter().chain(own),
        );
        let mut arguments = Vec::new();
        for (index, word) in words.iter().enumerate() {
            let Some(argument) = module.argument_at(index) else {
                break;
            };
            let place = text.place(word);
            let value = self.value(argument, &word.value).unwrap_or_else(|| {
                // Only a file of `/int` can define it.
                let headline =
                    format!("Unsupported use of {}, defined in /int", Shown(&word.value));
                self.error(&place, "import error", headline);
                Value::LeftOut
            });
            arguments.push(Item { value, place });
        }
        self.content.blocks.push(Block {
            name: match name {
                Some(name) => BlockName::Given(text.item(name)),
                None => BlockName::None(text.place(&statement.arguments[0])),
            },
            module,
            arguments,
        });
    }

    /// Resolves a word; `None` for a name that no line outside of `/int`
    /// defines.
    fn value(&self, argument: &Declaration, word: &str) -> Option<Value> {
        if argument.kind.is_optional() && word == "-" {
            return Some(Value::LeftOut);
        }
        Some(match &argument.kind {
            ArgumentKind::Schedule { .. } => Value::Schedule(*self.names.schedules.get(word)?),
            ArgumentKind::Peripheral { .. } => match self.names.tags.get(word)? {
                Tag::Board => Value::Board(word.to_owned()),
                Tag::Own(index) => Value::Peripheral(*index),
            },
            ArgumentKind::Text { .. } => Value::Constant(ArgumentValue::Text(word.to_owned())),
            ArgumentKind::Instance { .. } => match self.names.blocks.get(word) {
                Some(index) => Value::Block(*index),
                // The compiler reports the name.
                None => Value::Constant(ArgumentValue::Text(word.to_owned())),
            },
            ArgumentKind::Const(constant) => Value::Constant(match constant {
                Constant::Float { .. } => {
                    ArgumentValue::Number(Real::new(word.parse().ok()?)?.literal().clone())
                }
                Constant::Int { .. } => {
                    let number: i32 = word.parse().ok()?;
                    ArgumentValue::Number(number.into())
                }
                Constant::Bool { .. } => ArgumentValue::Bool(word == "true"),
            }),
            ArgumentKind::Link { .. } => match word.strip_prefix('@') {
                Some(name) => Value::Param(*self.names.params.get(name)?),
                None => {
                    let (name, output) = word.split_once('.')?;
                    Value::Output {
                        block: *self.names.blocks.get(name)?,
                        output: output.to_owned(),
                    }
                }
            },
        })
    }
}

/// Builds a diagnostic at a place of the netlist.
pub fn diagnostic(
    place: &Location,
    severity: Severity,
    code: &'static str,
    headline: String,
) -> Diagnostic {
    Diagnostic {
        path: place.path.to_string(),
        position: place.position,
        severity,
        code,
        headline,
        detail: Detail::None,
    }
}

/// Returns the tags of the board that blocks use.
pub fn board_tags(content: &Content<'_>) -> BTreeSet<String> {
    let arguments = content.blocks.iter().flat_map(|block| &block.arguments);
    let tags = arguments.filter_map(|item| match &item.value {
        Value::Board(tag) => Some(tag.clone()),
        _ => None,
    });
    tags.collect()
}
