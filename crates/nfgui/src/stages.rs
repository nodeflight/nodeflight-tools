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

//! Stages of the netlist: the panel, and the edits of their questions.
//!
//! A button of the panel belongs to the project in which the user presses it, and a
//! question to the one that it was opened for. The edits name the files of this
//! project, so they are refused when one of them has changed.

use eframe::egui::{
    Align, Button, Frame, Label, Layout, PointerButton, Rect, Response, RichText, ScrollArea, Ui,
    accesskit,
};
use egui_phosphor::regular as icon;
use nf_app::command::{BlocksOfStage, Command, RemovedStage};
use nf_app::{Revisions, Snapshot, Stage, Version};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{Name, Source, WireReference};
use nf_diagram::{Edit, ItemId, free_name};

use crate::bars::{counted, keyed};
use crate::command::Request;

/// Most stages that a netlist can have.
const MAX: usize = 13;
/// Names that a sentence lists.
const NAMES: usize = 6;

/// Action on a stage that the user asks for in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageAct {
    /// Asks for the name of a stage that takes blocks of the top graph.
    Add(Vec<Name>),
    /// Asks for another name.
    Rename(Name),
    Move(Name, Direction),
    /// Asks what happens to the blocks, if there are any.
    Remove(Name),
}

/// Direction in the order of loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Earlier,
    Later,
}

impl StageAct {
    pub fn label(&self) -> String {
        match self {
            Self::Add(_) => "Add stage".to_owned(),
            Self::Rename(stage) => format!("Rename stage {stage}"),
            Self::Move(stage, Direction::Earlier) => format!("Move stage {stage} up"),
            Self::Move(stage, Direction::Later) => format!("Move stage {stage} down"),
            Self::Remove(stage) => format!("Remove stage {stage}"),
        }
    }
}

fn edit(label: String, command: Command, revisions: Revisions) -> Edit {
    Edit {
        label,
        commands: vec![command],
        revisions,
        select: Vec::new(),
        unset: Vec::new(),
        slots: Vec::new(),
    }
}

fn invalid(name: &str) -> String {
    nf_diagram::Refusal::Name(name.to_owned()).to_string()
}

/// Returns names as the part of a sentence.
fn list<T: AsRef<str>>(names: &[T]) -> String {
    let shown: Vec<&str> = names.iter().take(NAMES).map(AsRef::as_ref).collect();
    let more = match names.len().saturating_sub(NAMES) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!("{}{more}", shown.join(", "))
}

/// Returns the edit that moves a stage by one place; `None` when it has no place there.
pub fn moved(project: &Snapshot, stage: &Name, direction: Direction) -> Option<Edit> {
    let stages = project.stages();
    let at = stages.iter().position(|own| own.name == stage)?;
    let before = match direction {
        Direction::Earlier => Some(stages[at.checked_sub(1)?].name.clone()),
        Direction::Later => {
            stages.get(at + 1)?;
            stages.get(at + 2).map(|next| next.name.clone())
        }
    };
    let command = Command::MoveStage {
        name: stage.clone(),
        before,
    };
    let label = StageAct::Move(stage.clone(), direction).label();
    Some(edit(label, command, project.stage_revisions()))
}

/// Returns the edit that moves blocks of the top graph to a stage.
pub fn assigned(project: &Snapshot, blocks: Vec<Name>, stage: &Name) -> Edit {
    let subject = match blocks.as_slice() {
        [block] => block.to_string(),
        blocks => counted(blocks.len(), "block"),
    };
    let label = format!("Move {subject} to stage {stage}");
    let stage = stage.clone();
    let command = Command::SetBlockStage { blocks, stage };
    edit(label, command, project.stage_revisions())
}

/// Returns the stages that lose their last block with `blocks`. The first stage stays
/// without one.
pub fn emptied<'a>(stages: &[Stage<'a>], blocks: &[Name]) -> Vec<&'a str> {
    let later = stages.iter().skip(1);
    let emptied = later.filter(|stage| {
        !stage.blocks.is_empty() && stage.blocks.iter().all(|block| blocks.contains(block))
    });
    emptied.map(|stage| stage.name.as_str()).collect()
}

/// Returns the stages that went with their last block, by a step whose commands do not
/// name them.
pub fn gone(before: &Snapshot, after: &Snapshot, commands: &[Command]) -> Vec<String> {
    let named: Vec<&Name> = commands
        .iter()
        .filter_map(|command| match command {
            Command::RemoveStage(RemovedStage { name, .. }) | Command::RenameStage { name, .. } => {
                Some(name)
            }
            _ => None,
        })
        .collect();
    let left = after.stages();
    let is_gone =
        |stage: &Name| !named.contains(&stage) && !left.iter().any(|other| other.name == stage);
    // The stage without a node is no stage that others can take away.
    if before
        .project()
        .project()
        .content()
        .output
        .stages
        .is_empty()
    {
        return Vec::new();
    }
    let stages = before.stages().into_iter();
    let gone = stages.filter(|stage| is_gone(stage.name));
    gone.map(|stage| stage.name.to_string()).collect()
}

/// Returns whether commands can make a block read a later stage.
pub fn changes_order(commands: &[Command]) -> bool {
    commands.iter().any(|command| {
        matches!(
            command,
            Command::AddStage { .. }
                | Command::MoveStage { .. }
                | Command::RemoveStage(_)
                | Command::SetBlockStage { .. }
        )
    })
}

/// Returns the findings about reads of a later stage.
pub fn late_reads(found: &[Diagnostic]) -> Vec<String> {
    let late = found.iter().filter(|found| {
        found.code == "stage error" && found.headline.contains("defined in later stage")
    });
    late.map(ToString::to_string).collect()
}

/// Stage that a project gets as soon as it has a name.
#[derive(Debug, Clone)]
pub struct NewStage {
    pub project: Snapshot,
    pub blocks: Vec<Name>,
}

impl NewStage {
    pub fn free_name(&self) -> String {
        let stages = self.project.stages();
        let is_used = |name: &str| {
            let mut stages = stages.iter();
            stages.any(|stage| stage.name.eq_ignore_ascii_case(name))
        };
        free_name("stage", is_used).map_or(String::new(), |name| name.to_string())
    }

    /// Returns what the project gets, for the question.
    pub fn description(&self) -> String {
        let count = counted(self.blocks.len(), "block");
        let blocks = list(&self.blocks);
        let mut text = format!("The new stage loads last and takes {count}: {blocks}.");
        for stage in emptied(&self.project.stages(), &self.blocks) {
            text += &format!(" Stage {stage} loses its last block and goes.");
        }
        text
    }

    pub fn edit(&self, name: &str) -> Result<Edit, String> {
        let name = Name::new(name).ok_or_else(|| invalid(name))?;
        let label = format!("Add stage {name}");
        let command = Command::AddStage {
            name,
            blocks: self.blocks.clone(),
            before: None,
        };
        Ok(edit(label, command, self.project.stage_revisions()))
    }
}

/// Stage that gets another name.
#[derive(Debug, Clone)]
pub struct RenamedStage {
    pub project: Snapshot,
    pub stage: Name,
}

impl RenamedStage {
    pub fn edit(&self, to: &str) -> Result<Edit, String> {
        let to = Name::new(to).ok_or_else(|| invalid(to))?;
        let label = format!("Rename stage {} to {to}", self.stage);
        let command = Command::RenameStage {
            name: self.stage.clone(),
            to,
        };
        Ok(edit(label, command, self.project.stage_revisions()))
    }
}

/// What happens to the blocks of a stage that is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Previous,
    Next,
    Delete,
}

impl Fate {
    pub const ALL: [Self; 3] = [Self::Previous, Self::Next, Self::Delete];
}

/// Line of the question about the blocks of a removed stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// What the choice does, or the reason why it is not possible.
    pub effect: Result<String, String>,
}

/// Stage with blocks that the user wants to remove, in the project that the question
/// shows.
#[derive(Debug, Clone)]
pub struct Removal {
    project: Snapshot,
    stage: Name,
    /// Result of the preview, which takes too long for every frame.
    deletion: Result<(), String>,
}

impl Removal {
    pub fn new(project: Snapshot, stage: Name) -> Self {
        let mut removal = Self {
            project,
            stage,
            deletion: Ok(()),
        };
        let command = removal.command(BlocksOfStage::Delete(removal.blocks()));
        if let Some(reason) = removal.project.refusal(&[command]) {
            removal.deletion = Err(reason.headline().to_owned());
        }
        removal
    }

    pub fn stage(&self) -> &Name {
        &self.stage
    }

    /// Returns whether `project` has the files that the question shows.
    pub fn is_about(&self, project: &Snapshot) -> bool {
        project.version() == self.project.version()
            || project.own_revisions() == self.project.own_revisions()
    }

    pub fn blocks(&self) -> Vec<Name> {
        let stages = self.project.stages().into_iter();
        let own = stages.filter(|stage| *stage.name == self.stage);
        own.flat_map(|stage| stage.blocks).cloned().collect()
    }

    /// Returns the stage that a choice merges into.
    fn target(&self, fate: Fate) -> Option<Name> {
        let stages = self.project.stages();
        let at = stages.iter().position(|own| *own.name == self.stage)?;
        let target = match fate {
            Fate::Previous => at.checked_sub(1)?,
            Fate::Next => at + 1,
            Fate::Delete => return None,
        };
        stages.get(target).map(|stage| stage.name.clone())
    }

    fn command(&self, blocks: BlocksOfStage) -> Command {
        Command::RemoveStage(RemovedStage {
            name: self.stage.clone(),
            blocks: Some(blocks),
        })
    }

    /// Returns the line of a choice.
    pub fn choice(&self, fate: Fate) -> Choice {
        let stage = &self.stage;
        let count = counted(self.blocks().len(), "block");
        let merge = |word: &str, end: &str| match self.target(fate) {
            Some(target) => Choice {
                label: format!("Merge into {word} stage {target}"),
                effect: Ok(format!("{target} takes {count}. The graph stays the same.")),
            },
            None => Choice {
                label: format!("Merge into {word} stage"),
                effect: Err(format!("{stage} is the {end} stage")),
            },
        };
        match fate {
            Fate::Previous => merge("previous", "first"),
            Fate::Next => merge("next", "last"),
            Fate::Delete => Choice {
                label: format!("Delete {count}"),
                effect: self.deletion.clone().map(|()| self.losses()),
            },
        }
    }

    /// Returns what the project loses with the blocks.
    fn losses(&self) -> String {
        let blocks = self.blocks();
        let content = self.project.project();
        let (mut wires, mut open) = (0, Vec::new());
        for block in &content.top().content().blocks {
            let is_own = blocks.contains(&block.name.value);
            for input in &block.inputs {
                let Source::Wire { from, .. } = &input.source else {
                    continue;
                };
                let is_read = matches!(&from.value, WireReference::Output { block, .. }
                    if blocks.contains(block));
                wires += usize::from(is_own || is_read);
                if is_read && !is_own {
                    open.push(format!("{}.{}", block.name.value, input.name.value));
                }
            }
        }
        let values = content
            .variables()
            .iter()
            .flat_map(|file| &file.content().values);
        let values = values.filter(|value| {
            let block = value.name.value.split_once('/').map(|(block, _)| block);
            block.is_some_and(|block| blocks.iter().any(|own| **own == *block))
        });
        let losses = [
            (blocks.len(), "block"),
            (wires, "wire"),
            (values.count(), "value"),
        ];
        let losses = losses.into_iter().filter(|(count, _)| *count > 0);
        let losses: Vec<String> = losses.map(|(count, noun)| counted(count, noun)).collect();
        let mut text = format!("Removes {}.", losses.join(", "));
        if !open.is_empty() {
            text += &format!(" Inputs without source then: {}.", list(&open));
        }
        text
    }

    /// Returns the edit of a choice; `None` for one that is not possible.
    pub fn edit(&self, fate: Fate) -> Option<Edit> {
        let choice = self.choice(fate);
        choice.effect.ok()?;
        let stage = &self.stage;
        let (label, blocks) = match self.target(fate) {
            Some(into) => (
                format!("Remove stage {stage}, merge into {into}"),
                BlocksOfStage::Merge(into),
            ),
            None => {
                let blocks = self.blocks();
                let count = counted(blocks.len(), "block");
                let label = format!("Remove stage {stage} with {count}");
                (label, BlocksOfStage::Delete(blocks))
            }
        };
        // The question tells values as well.
        let revisions = self.project.own_revisions();
        Some(edit(label, self.command(blocks), revisions))
    }

    /// Returns the edit that removes a stage without blocks, which needs no question.
    /// It is refused when the stage has got one.
    pub fn without_blocks(&self) -> Option<Edit> {
        let blocks = self.blocks();
        let label = StageAct::Remove(self.stage.clone()).label();
        let revisions = self.project.stage_revisions();
        blocks.is_empty().then(|| {
            edit(
                label,
                self.command(BlocksOfStage::Delete(blocks)),
                revisions,
            )
        })
    }
}

/// What the panel shows of the window.
pub struct View<'a> {
    pub project: &'a Snapshot,
    /// Reason why the project cannot be changed.
    pub barrier: Option<&'static str>,
    /// Selected items of the open graph; `None` when it is not the top graph.
    pub selected: Option<Vec<ItemId>>,
}

/// State of the panel between frames.
#[derive(Debug, Default)]
pub struct StagePanel {
    /// Stage that the user has chosen to see in the graph.
    chosen: Option<String>,
    /// Stage that the graph marks: the one under the pointer or the chosen one, while
    /// the panel is on the window.
    marked: Option<String>,
    held: Option<Held>,
    /// Arrow that the pointer has clicked and not left. The arrow of another stage takes
    /// its place with the move, so a repeated click would move that one.
    clicked: Option<Rect>,
}

/// Button that is down.
#[derive(Debug)]
struct Held {
    name: String,
    /// Project in which the press began.
    project: Snapshot,
}

/// Button of a stage.
struct Tool {
    icon: &'static str,
    act: StageAct,
    /// Reason why the action is not possible.
    barrier: Option<String>,
}

impl StagePanel {
    /// Returns the stage that the graph marks in this frame.
    pub fn take_marked(&mut self) -> Option<String> {
        self.marked.take()
    }

    /// Follows a change that the window makes for the user, such as the end of the
    /// entry of a text by a press on a button here.
    pub fn applied(&mut self, before: Version, project: &Snapshot) {
        if let Some(held) = &mut self.held
            && held.project.version() == before
        {
            held.project = project.clone();
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View<'_>, requests: &mut Vec<Request>) {
        let stages = view.project.stages();
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let is_there = |place: &Rect| pointer.is_some_and(|pointer| place.contains(pointer));
        self.clicked = self.clicked.filter(is_there);
        if let Some(barrier) = view.barrier {
            ui.add(Label::new(format!("{} {barrier}", icon::LOCK_SIMPLE)).wrap());
        }
        self.add(ui, view, stages.len(), requests);
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let order = "Order of loading, the most critical stage first";
            ui.add(Label::new(RichText::new(order).weak().small()).wrap());
            for (index, stage) in stages.iter().enumerate() {
                keyed(ui, ("stage", stage.name.as_str()), |ui| {
                    self.stage(ui, view, &stages, index, requests);
                });
            }
            if let [stage] = stages.as_slice() {
                let text = format!(
                    "{} is the only stage. It has every block and cannot be removed.",
                    stage.name
                );
                ui.add(Label::new(RichText::new(text).small()).wrap());
            }
        });
    }

    /// Shows the button for a new stage, and what it takes or lacks.
    fn add(&mut self, ui: &mut Ui, view: &View<'_>, count: usize, requests: &mut Vec<Request>) {
        let blocks = view.selected.as_ref().map(|items| {
            let blocks = items.iter().filter_map(|item| match item {
                ItemId::Block(name) => Name::new(name),
                ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => None,
            });
            blocks.collect::<Vec<Name>>()
        });
        let possible = match blocks {
            _ if view.barrier.is_some() => Err(view.barrier.unwrap_or_default().to_owned()),
            _ if count >= MAX => Err(format!("A project has at most {MAX} stages")),
            None => Err("A stage takes blocks of the top graph, which is not open".to_owned()),
            Some(blocks) if blocks.is_empty() => {
                Err("A stage needs a block: select blocks of the top graph".to_owned())
            }
            Some(blocks) => Ok(blocks),
        };
        let button = Button::new(format!("{}  Add stage", icon::PLUS));
        let response = keyed(ui, "add", |ui| ui.add_enabled(possible.is_ok(), button));
        let name = "Add stage";
        crate::bars::name(&response, name);
        let project = self.pressed(name, &response, view.project);
        let text = match possible {
            Ok(blocks) => {
                let text = format!("Takes {}", counted(blocks.len(), "selected block"));
                if let Some(project) = project {
                    let act = StageAct::Add(blocks);
                    requests.push(Request::Stage { project, act });
                }
                text
            }
            Err(reason) => {
                // The line above the button has the reason for all buttons.
                if view.barrier.is_some() {
                    response.on_disabled_hover_text(reason);
                    return;
                }
                reason
            }
        };
        ui.add(Label::new(RichText::new(text).small()).wrap());
    }

    fn stage(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        stages: &[Stage<'_>],
        index: usize,
        requests: &mut Vec<Request>,
    ) {
        let stage = &stages[index];
        let name = stage.name.as_str();
        let is_chosen = self.chosen.as_deref() == Some(name);
        let shown = Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                let layout = Layout::right_to_left(Align::Center);
                ui.with_layout(layout, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for tool in tools(view, stages, index) {
                        self.tool(ui, view, tool, requests);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let text = format!("{}  {name}", index + 1);
                        let title = Button::selectable(is_chosen, RichText::new(text).strong());
                        let title = ui.add(title.truncate());
                        crate::bars::name(&title, &format!("Stage {name}"));
                        let title = title.on_hover_text("Mark the blocks in the graph");
                        if title.clicked() {
                            self.chosen = (!is_chosen).then(|| name.to_owned());
                        }
                    });
                });
            });
            let blocks: Vec<&str> = stage.blocks.iter().map(|block| block.as_str()).collect();
            let text = if blocks.is_empty() {
                "No block".to_owned()
            } else {
                blocks.join(", ")
            };
            let label = ui.add(Label::new(RichText::new(&text).weak()).wrap());
            // A block of the graph can have the same text as its name.
            ui.ctx().accesskit_node_builder(label.id, |node| {
                node.set_role(accesskit::Role::TextInput);
                node.set_read_only();
                node.set_label(format!("Blocks of stage {name}"));
                node.set_value(text.as_str());
            });
        });
        let is_under = ui.rect_contains_pointer(shown.response.rect);
        // The pointer comes before the choice.
        if is_under || is_chosen && self.marked.is_none() {
            self.marked = Some(name.to_owned());
        }
    }

    fn tool(&mut self, ui: &mut Ui, view: &View<'_>, tool: Tool, requests: &mut Vec<Request>) {
        let name = tool.act.label();
        let is_move = matches!(tool.act, StageAct::Move(..));
        let is_resting = is_move && self.clicked.is_some();
        let resting = is_resting.then(|| "Move the pointer away before the next click".to_owned());
        let barrier = tool.barrier.or(resting);
        let button = Button::new(tool.icon).small().frame_when_inactive(false);
        let response = keyed(ui, &name, |ui| ui.add_enabled(barrier.is_none(), button));
        crate::bars::name(&response, &name);
        if let Some(project) = self.pressed(&name, &response, view.project) {
            // A key acts on the focus, which moves with the stage.
            if is_move && response.clicked_by(PointerButton::Primary) {
                self.clicked = Some(response.rect);
            }
            let act = tool.act;
            requests.push(Request::Stage { project, act });
        }
        match barrier {
            None => response.on_hover_text(name),
            Some(reason) => response.on_disabled_hover_text(format!("{name}\n{reason}")),
        };
    }

    /// Returns the project in which the user pressed a button, once it is clicked.
    fn pressed(&mut self, name: &str, button: &Response, project: &Snapshot) -> Option<Snapshot> {
        let is_held = self.held.as_ref().is_some_and(|held| held.name == name);
        if button.clicked() {
            // A key has no press before the click.
            let held = self.held.take().filter(|_| is_held);
            return Some(held.map_or_else(|| project.clone(), |held| held.project));
        }
        if !button.is_pointer_button_down_on() {
            if is_held {
                self.held = None;
            }
        } else if !is_held {
            self.held = Some(Held {
                name: name.to_owned(),
                project: project.clone(),
            });
        }
        None
    }
}

/// Returns the buttons of a stage, the last one first.
fn tools(view: &View<'_>, stages: &[Stage<'_>], index: usize) -> [Tool; 4] {
    let stage = stages[index].name;
    let is_last = index + 1 == stages.len();
    // Another first stage gives the former one an `include`, which needs a block.
    let is_fixed = stages[0].blocks.is_empty();
    let first = || format!("Stage {} has no block, so it stays first", stages[0].name);
    let barrier = |own: Option<String>| view.barrier.map(str::to_owned).or(own);
    let tool = |icon, act, own| Tool {
        icon,
        act,
        barrier: barrier(own),
    };
    let only = (stages.len() == 1).then(|| "The only stage has every block".to_owned());
    let up = match index {
        0 => Some("The first stage".to_owned()),
        1 if is_fixed => Some(first()),
        _ => None,
    };
    let down = match index {
        _ if is_last => Some("The last stage".to_owned()),
        0 if is_fixed => Some(first()),
        _ => None,
    };
    let act = |direction| StageAct::Move(stage.clone(), direction);
    [
        tool(icon::TRASH, StageAct::Remove(stage.clone()), only),
        tool(icon::PENCIL_SIMPLE, StageAct::Rename(stage.clone()), None),
        tool(icon::ARROW_DOWN, act(Direction::Later), down),
        tool(icon::ARROW_UP, act(Direction::Earlier), up),
    ]
}
