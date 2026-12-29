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

//! Command line, and its errors in the form of the other messages.

use std::io::{self, Write};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};

use nf_app::Revision;
use nf_core::netlist::DeviceDirectory;
use nf_record::{Name, Period, Type};

/// Tools for NodeFlight netlists and project files.
#[derive(Debug, Parser)]
#[command(name = "nfutil", version, disable_help_subcommand = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Maintains the catalog of a project.
    #[command(subcommand)]
    Catalog(CatalogCommand),
    /// Checks netlists, projects and single project files.
    Check(CheckArgs),
    /// Prints the difference in meaning of two versions of a file.
    Diff(DiffArgs),
    /// Prints the digest of a configuration, as the device computes it.
    Digest(DigestArgs),
    /// Applies edit commands to a project, all or none.
    Edit(EditArgs),
    /// Rewrites KDL files in their canonical form.
    Fmt(FmtArgs),
    /// Creates a project from a netlist.
    Import(ImportArgs),
    /// Accepts the present content of files in the `lock` nodes of a project.
    Lock(LockArgs),
    /// Creates a project without blocks.
    New(NewArgs),
    /// Describes a project as JSON.
    Query(QueryArgs),
    /// Describes and converts records of samples, `.nfrec`.
    #[command(subcommand)]
    Record(RecordCommand),
    /// Draws a graph as SVG.
    Render(RenderArgs),
}

#[derive(Debug, Subcommand)]
pub enum CatalogCommand {
    /// Replaces the catalog of a project by the one of a firmware build.
    Import(CatalogImportArgs),
}

#[derive(Debug, Args)]
pub struct CatalogImportArgs {
    /// Catalog directory that the firmware build wrote.
    #[arg(value_name = "SOURCE")]
    pub source: PathBuf,
    /// Catalog directory of the project: missing, empty, or with a catalog.
    #[arg(value_name = "CATALOG_DIR")]
    pub directory: PathBuf,
}

#[derive(Debug, Subcommand)]
pub enum RecordCommand {
    /// Prints the header of a record, and number, gaps and duration of its
    /// samples.
    Info(RecordInfoArgs),
    /// Writes the samples of a record as a CSV table.
    ToCsv(RecordToCsvArgs),
    /// Writes a record with the samples of a CSV table.
    FromCsv(RecordFromCsvArgs),
}

#[derive(Debug, Args)]
pub struct RecordInfoArgs {
    /// Record to describe; `-` is stdin.
    #[arg(value_name = "RECORD")]
    pub record: PathBuf,
}

#[derive(Debug, Args)]
pub struct RecordToCsvArgs {
    /// Record to convert; `-` is stdin.
    #[arg(value_name = "RECORD")]
    pub record: PathBuf,
    /// Table to write in place of stdout.
    #[arg(value_name = "CSV")]
    pub table: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct RecordFromCsvArgs {
    /// Type of a channel: float, bool or int. A channel without the option is
    /// float.
    #[arg(long = "type", value_name = "CHANNEL=TYPE", value_parser = parse_channel_type)]
    pub types: Vec<(String, Type)>,
    /// Name of the schedule of the samples.
    #[arg(long, value_name = "NAME", value_parser = parse_schedule)]
    pub schedule: Option<Name>,
    /// Nominal period of the schedule, before decimation.
    #[arg(long, value_name = "SECONDS", value_parser = parse_period)]
    pub period: Option<Period>,
    /// Runs of the schedule per sample.
    #[arg(long, value_name = "RUNS", default_value = "1", value_parser = parse_decimation)]
    pub decimation: NonZeroU32,
    /// Table to convert; `-` is stdin.
    #[arg(value_name = "CSV")]
    pub table: PathBuf,
    /// Record to write.
    #[arg(value_name = "RECORD")]
    pub record: PathBuf,
}

fn parse_channel_type(text: &str) -> Result<(String, Type), &'static str> {
    let (name, value_type) = text.rsplit_once('=').ok_or("expected <channel>=<type>")?;
    let value_type = match value_type {
        "float" => Type::Float,
        "bool" => Type::Bool,
        "int" => Type::Int,
        _ => return Err("expected type float, bool or int"),
    };
    Ok((name.to_owned(), value_type))
}

fn parse_schedule(text: &str) -> Result<Name, &'static str> {
    Name::new(text).ok_or("expected 1 to 64 bytes")
}

fn parse_period(text: &str) -> Result<Period, &'static str> {
    let seconds = text.parse().ok().and_then(Period::from_seconds);
    seconds.ok_or("expected finite number above 0")
}

fn parse_decimation(text: &str) -> Result<NonZeroU32, &'static str> {
    text.parse()
        .map_err(|_| "expected integer from 1 to 4294967295")
}

#[derive(Debug, Args)]
pub struct ImportArgs {
    /// Start file of the configuration; `-` is stdin.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,
    /// Catalog directory, which is copied into the project.
    #[arg(long, value_name = "CATALOG_DIR")]
    pub catalog: PathBuf,
    /// Directory of the new project, missing or empty.
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Name of the project in place of the one of the stage.
    #[arg(long, value_name = "PROJECT")]
    pub name: Option<String>,
    #[command(flatten)]
    pub maps: MapArgs,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// Name of the project.
    #[arg(long, value_name = "PROJECT")]
    pub name: String,
    /// Catalog directory, which is copied into the project.
    #[arg(long, value_name = "CATALOG_DIR")]
    pub catalog: PathBuf,
    /// Directory of the new project, missing or empty.
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Netlists, each the start file of a load of its own; projects, each with
    /// the files that it names; other project files. `-` is a netlist on stdin.
    #[arg(required = true, value_name = "FILE")]
    pub files: Vec<PathBuf>,
    #[command(flatten)]
    pub maps: MapArgs,
    #[command(flatten)]
    pub catalog: CatalogArgs,
    /// Form of the diagnostics: text on stderr, or a JSON array on stdout.
    #[arg(long, value_enum, default_value_t = Format::Text, value_name = "FORMAT")]
    pub format: Format,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// Old version; `/dev/null` for a file that is added.
    #[arg(value_name = "OLD")]
    pub old: PathBuf,
    /// New version; `/dev/null` for a file that is removed.
    #[arg(value_name = "NEW")]
    pub new: PathBuf,
    /// Lists the changes of the layout of graphs.
    #[arg(long)]
    pub layout: bool,
}

#[derive(Debug, Args)]
pub struct DigestArgs {
    /// Start file of the load; `-` is stdin.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,
    #[command(flatten)]
    pub maps: MapArgs,
    /// Prints the parameter digest in place of the config digest.
    #[arg(long, conflicts_with = "stream")]
    pub params: bool,
    /// Prints the canonical stream in place of its digest.
    #[arg(long)]
    pub stream: bool,
    /// Prints the outcome of the load in a further line.
    #[arg(long)]
    pub outcome: bool,
}

#[derive(Debug, Args)]
pub struct EditArgs {
    /// Project to change.
    #[arg(value_name = "PROJECT")]
    pub project: PathBuf,
    /// JSON array of commands; `-` is stdin.
    #[arg(value_name = "COMMANDS")]
    pub commands: PathBuf,
    /// Prints the changes of each file, and writes nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Applies the commands only while the file at the project path has this
    /// revision, as `query` gives it.
    #[arg(long = "revision", value_name = "PATH=REVISION", value_parser = parse_revision)]
    pub revisions: Vec<(String, Revision)>,
}

fn parse_revision(text: &str) -> Result<(String, Revision), &'static str> {
    let revision = text.rsplit_once('=').and_then(|(path, revision)| {
        let revision = Revision::parse(revision)?;
        (!path.is_empty()).then(|| (path.to_owned(), revision))
    });
    revision.ok_or("expected <path>=<revision> with 12 hexadecimal digits")
}

#[derive(Debug, Args)]
pub struct FmtArgs {
    /// Files, and directories to search for them; `-` formats stdin to stdout.
    #[arg(required = true, value_name = "PATH")]
    pub paths: Vec<PathBuf>,
    /// Writes nothing, and reports the files that are not in canonical form.
    #[arg(long)]
    pub check: bool,
}

#[derive(Debug, Args)]
pub struct LockArgs {
    /// Project to change.
    #[arg(value_name = "PROJECT")]
    pub project: PathBuf,
    /// Project paths of files whose `lock` node gets the present digest.
    #[arg(value_name = "PATH")]
    pub paths: Vec<String>,
    /// Writes the present digest into every `lock` node.
    #[arg(long, conflicts_with = "paths")]
    pub all: bool,
    /// Adds a `lock` node for the file at this project path.
    #[arg(long = "add", value_name = "PATH")]
    pub added: Vec<String>,
    /// Prints the digests, and writes nothing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
#[command(disable_help_subcommand = true)]
pub struct QueryArgs {
    /// Project to describe.
    #[arg(value_name = "PROJECT")]
    pub project: PathBuf,
    #[command(subcommand)]
    pub subject: Subject,
}

/// Subject of a query. A `GRAPH` is the path of a file, the name of a graph
/// of the project, or `<library>/<graph>`.
#[derive(Debug, Subcommand)]
pub enum Subject {
    /// Project file, libraries, catalog, and the access to each file.
    Project,
    /// One graph, by default the top graph.
    Graph {
        #[arg(value_name = "GRAPH")]
        graph: Option<String>,
    },
    /// One block with the description of its module or graph.
    Block {
        #[arg(value_name = "GRAPH")]
        graph: String,
        #[arg(value_name = "BLOCK")]
        block: String,
    },
    /// Params of the netlist with their values.
    Params,
    /// Peripherals of the project and of the board.
    Peripherals,
    /// Names of the modules, quantities and peripheral instances.
    Catalog,
    /// One module of the catalog.
    Module {
        #[arg(value_name = "MODULE")]
        module: String,
    },
    /// Pins and DMA streams of the chip with the peripheral slots that accept them, or
    /// one peripheral instance with the resources of its slots.
    Chip {
        #[arg(value_name = "INSTANCE")]
        instance: Option<String>,
    },
    /// Errors, warnings and infos of the project.
    Diagnostics,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    /// Project, or a graph file, which is drawn without its project; `-` is a
    /// graph on stdin.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,
    /// Graph of the project in place of the top graph: `<graph>`, or
    /// `<library>/<graph>`.
    #[arg(long, value_name = "REFERENCE")]
    pub graph: Option<String>,
    /// Catalog directory with the modules of a graph file.
    #[arg(long, value_name = "CATALOG_DIR")]
    pub catalog: Option<PathBuf>,
    /// SVG file to write in place of stdout.
    #[arg(long, value_name = "SVG")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct CatalogArgs {
    /// Checks modules and peripherals as well: a catalog directory, or
    /// description files and directories to search for them.
    #[arg(long = "catalog", value_name = "PATH")]
    pub paths: Vec<PathBuf>,
    /// Chip of the description files, such as stm32f722xe.
    #[arg(long, requires = "paths", value_name = "TARGET")]
    pub target: Option<String>,
}

#[derive(Debug, Args)]
pub struct MapArgs {
    /// Serves a directory of the device, such as /ext, from a local one.
    #[arg(long = "map", value_name = "DEVICE_DIR=DIR", value_parser = parse_map)]
    pub maps: Vec<Map>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Json,
}

/// Source of a directory of the device.
#[derive(Debug, Clone)]
pub struct Map {
    pub device: DeviceDirectory,
    pub local: PathBuf,
}

fn parse_map(text: &str) -> Result<Map, String> {
    let (device, local) = text
        .split_once('=')
        .filter(|(_, local)| !local.is_empty())
        .ok_or("expected <device directory>=<directory>")?;
    Ok(Map {
        device: DeviceDirectory::new(device)
            .ok_or("expected device directory of one component, such as /ext")?,
        local: PathBuf::from(local),
    })
}

/// Prints the help, the version or a usage error, and returns the exit code.
pub fn report(error: &clap::Error) -> ExitCode {
    if !error.use_stderr() {
        return match error.print() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::from(2),
        };
    }
    let mut text = format!("[usage error]: {}\n", headline(error));
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        text.push_str(&format!("{usage}\n"));
    } else if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        // clap gives the whole help as the text of this error.
        text.push_str(&format!("{}\n", Cli::command().render_usage()));
    }
    // Without a working stderr, the exit code is all that is left.
    let _ = io::stderr().write_all(text.as_bytes());
    ExitCode::from(2)
}

fn headline(error: &clap::Error) -> String {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(" or "),
        _ => String::new(),
    };
    let argument = context(ContextKind::InvalidArg);
    let value = context(ContextKind::InvalidValue);
    match error.kind() {
        ErrorKind::UnknownArgument => format!("Unknown argument `{argument}`"),
        ErrorKind::InvalidSubcommand => {
            format!(
                "Unknown command `{}`",
                context(ContextKind::InvalidSubcommand)
            )
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            "Missing command".to_owned()
        }
        ErrorKind::MissingRequiredArgument => format!("Missing argument `{argument}`"),
        ErrorKind::ArgumentConflict => {
            let other = context(ContextKind::PriorArg);
            if other == argument {
                format!("Duplicate argument `{argument}`")
            } else {
                format!("Invalid argument `{argument}` with `{other}`")
            }
        }
        ErrorKind::InvalidValue if value.is_empty() => format!("Missing value of `{argument}`"),
        ErrorKind::InvalidValue => {
            let values = context(ContextKind::ValidValue);
            format!("Invalid value `{value}` of `{argument}`, expected {values}")
        }
        ErrorKind::ValueValidation => {
            let reason = std::error::Error::source(error);
            let reason = reason
                .map(|source| format!(", {source}"))
                .unwrap_or_default();
            format!("Invalid value `{value}` of `{argument}`{reason}")
        }
        _ => "Invalid arguments".to_owned(),
    }
}
