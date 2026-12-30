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

use std::num::NonZeroU16;
use std::path::PathBuf;
use std::time::Duration;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{ArgGroup, Args, CommandFactory, Parser, Subcommand};

use nf_record::Name;
use nfcp::file::DevicePath;
use nfcp::monitor::Source;
use nfcp::param::ParameterName;

use crate::console::Console;

/// Deploys to and reads from a NodeFlight device.
#[derive(Debug, Parser)]
#[command(name = "nfdevice", version, disable_help_subcommand = true)]
pub struct Cli {
    /// Serial port of the device, required except for `update --dfu`.
    #[arg(long, global = true, value_name = "PORT")]
    pub port: Option<PathBuf>,
    /// Tries for this time to open a port that does not open yet, such as after a restart.
    #[arg(long, global = true, value_name = "SECONDS", value_parser = seconds)]
    pub wait: Option<Duration>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Writes the output of nfbuild to the device and restarts it.
    Deploy(DeployArgs),
    /// Copies a file from the device.
    Get(GetArgs),
    /// Prints what the device runs, and compares it with a build.
    Info(InfoArgs),
    /// Prints the log of the device.
    Log(LogArgs),
    /// Lists a directory of the device.
    Ls(LsArgs),
    /// Prints samples of a schedule as CSV, or lists the monitors of the device.
    Monitor(MonitorArgs),
    /// Takes the values of the device into the variables files of a project.
    Pull(PullArgs),
    /// Copies a file to the device, in place of an existing one.
    Put(PutArgs),
    /// Writes samples of a schedule to a record.
    Record(RecordArgs),
    /// Restarts the device and waits for the load of its configuration.
    Reset,
    /// Removes a file of the device.
    Rm(RmArgs),
    /// Replaces the firmware over the USB port of the device.
    Update(UpdateArgs),
    /// Lists, reads and writes the parameters of the device.
    Vars(VarsArgs),
}

#[derive(Debug, Args)]
pub struct DeployArgs {
    /// Output directory of nfbuild.
    #[arg(value_name = "BUILD_DIR")]
    pub build: PathBuf,
    /// Catalog of the build, to compare modules whose description differs on
    /// a device with another firmware.
    #[arg(long, value_name = "CATALOG_DIR")]
    pub catalog: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct GetArgs {
    /// File on the device.
    #[arg(value_name = "DEVICE_PATH", value_parser = device_path)]
    pub path: DevicePath,
    /// File or directory to write to; `-` is stdout. The default is the name
    /// of the file in the current directory.
    #[arg(value_name = "LOCAL")]
    pub local: Option<PathBuf>,
    /// Replaces an existing local file.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct InfoArgs {
    /// Output directory of nfbuild, or its manifest, to compare with.
    #[arg(value_name = "BUILD")]
    pub build: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct LogArgs {
    /// Ends after this time; without it, the log runs until interrupted.
    #[arg(long = "for", value_name = "SECONDS", value_parser = seconds)]
    pub duration: Option<Duration>,
}

#[derive(Debug, Args)]
pub struct LsArgs {
    /// Directory on the device; `/` lists the volumes.
    #[arg(value_name = "DEVICE_PATH", value_parser = directory)]
    pub directory: Directory,
}

/// Directory of the command line.
#[derive(Debug, Clone)]
pub enum Directory {
    Root,
    Path(DevicePath),
}

#[derive(Debug, Args)]
pub struct MonitorArgs {
    /// Schedule whose runs the device samples; without it, the command lists the
    /// monitors.
    #[arg(value_name = "SCHEDULE", value_parser = schedule, requires = "sources")]
    pub schedule: Option<Name>,
    /// `<instance>.<output>` of a module, or `@<parameter>`.
    #[arg(value_name = "SOURCE", value_parser = source)]
    pub sources: Vec<Source>,
    #[command(flatten)]
    pub options: StreamOptions,
}

#[derive(Debug, Args)]
pub struct RecordArgs {
    /// Record to write, `<name>.nfrec`.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,
    /// Schedule whose runs the device samples.
    #[arg(value_name = "SCHEDULE", value_parser = schedule)]
    pub schedule: Name,
    /// `<instance>.<output>` of a module, or `@<parameter>`.
    #[arg(required = true, value_name = "SOURCE", value_parser = source)]
    pub sources: Vec<Source>,
    #[command(flatten)]
    pub options: StreamOptions,
    /// Replaces an existing file.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct StreamOptions {
    /// Samples every n-th run of the schedule.
    #[arg(long, value_name = "N", value_parser = decimation, default_value = "1", requires = "schedule")]
    pub decimation: NonZeroU16,
    /// Monitor to use. The default is the free one with the largest buffer.
    #[arg(long, value_name = "NAME", requires = "schedule")]
    pub monitor: Option<String>,
    /// Ends after this time; without it, the stream runs until interrupted.
    #[arg(long = "for", value_name = "SECONDS", value_parser = seconds, requires = "schedule")]
    pub duration: Option<Duration>,
}

#[derive(Debug, Args)]
pub struct PullArgs {
    /// Project that the device runs.
    #[arg(value_name = "PROJECT")]
    pub project: PathBuf,
    /// Output of nfbuild that was deployed, in place of the files of the
    /// device.
    #[arg(long, value_name = "BUILD_DIR")]
    pub build: Option<PathBuf>,
    /// Also takes values that the device has unchanged since its start, where
    /// the project has others.
    #[arg(long)]
    pub all: bool,
    /// Prints the changes and writes nothing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct PutArgs {
    /// File to copy; `-` is stdin.
    #[arg(value_name = "LOCAL")]
    pub local: PathBuf,
    /// File on the device.
    #[arg(value_name = "DEVICE_PATH", value_parser = device_path)]
    pub path: DevicePath,
}

#[derive(Debug, Args)]
pub struct RmArgs {
    /// File on the device.
    #[arg(value_name = "DEVICE_PATH", value_parser = device_path)]
    pub path: DevicePath,
    /// Also removes a file that the configuration of the device uses.
    #[arg(long)]
    pub used: bool,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("content").required(true).args(["deployment", "restore"]))]
pub struct UpdateArgs {
    /// Output directory of the firmware build for the board.
    #[arg(value_name = "DEPLOYMENT_DIR")]
    pub deployment: Option<PathBuf>,
    /// Writes a backup of the whole flash in place of a deployment.
    #[arg(long, value_name = "BACKUP")]
    pub restore: Option<PathBuf>,
    /// Replaces /int with the one of the deployment. Without the option, /int
    /// stays as it is.
    #[arg(long, conflicts_with = "restore")]
    pub int: bool,
    /// Accepts a board with another name than the deployment, or without one.
    #[arg(long, conflicts_with = "restore")]
    pub other_board: bool,
    /// Accepts a backup of another chip of the same target.
    #[arg(long, conflicts_with = "deployment")]
    pub other_chip: bool,
    /// File for the backup of the flash. The default is a new file in the
    /// current directory.
    #[arg(long, value_name = "FILE")]
    pub backup: Option<PathBuf>,
    /// Writes no file for the backup of the flash. The present firmware cannot
    /// be restored then.
    #[arg(long, conflicts_with = "backup")]
    pub no_backup: bool,
    /// Accepts a port that is not known as the USB port of the device.
    #[arg(long, conflicts_with = "dfu")]
    pub other_port: bool,
    /// Uses a device that is in the boot loader already, by its boot button.
    #[arg(long)]
    pub dfu: bool,
    /// Target of the device in the boot loader, such as stm32f722xe.
    #[arg(long, value_name = "TARGET", requires = "dfu")]
    pub target: Option<String>,
}

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct VarsArgs {
    #[command(subcommand)]
    pub command: Option<VarsCommand>,
}

#[derive(Debug, Subcommand)]
pub enum VarsCommand {
    /// Prints the value of a parameter.
    Get {
        #[arg(value_name = "NAME", value_parser = parameter_name)]
        name: ParameterName,
    },
    /// Writes values, which last until the device restarts.
    Set {
        #[arg(required = true, value_name = "NAME=VALUE", value_parser = assignment)]
        assignments: Vec<Assignment>,
    },
}

/// Value to write, as the command line spells it.
#[derive(Debug, Clone)]
pub struct Assignment {
    pub name: ParameterName,
    pub value: String,
}

fn device_path(text: &str) -> Result<DevicePath, String> {
    DevicePath::new(text).map_err(|error| without_code(&error.to_string()))
}

fn directory(text: &str) -> Result<Directory, String> {
    if text == "/" {
        return Ok(Directory::Root);
    }
    // `ls /ext/` is a common spelling.
    let text = text.strip_suffix('/').unwrap_or(text);
    device_path(text).map(Directory::Path)
}

fn parameter_name(text: &str) -> Result<ParameterName, String> {
    ParameterName::new(text).map_err(|error| without_code(&error.to_string()))
}

fn assignment(text: &str) -> Result<Assignment, String> {
    // A name may contain `=`, a value never does.
    let (name, value) = text.rsplit_once('=').ok_or("expected <name>=<value>")?;
    Ok(Assignment {
        name: parameter_name(name)?,
        value: value.to_owned(),
    })
}

fn schedule(text: &str) -> Result<Name, String> {
    Name::new(text).ok_or_else(|| format!("expected 1 to {} bytes", nf_record::MAX_NAME_BYTES))
}

fn source(text: &str) -> Result<Source, String> {
    Source::new(text).map_err(|error| without_code(&error.to_string()))
}

fn decimation(text: &str) -> Result<NonZeroU16, String> {
    let error = |_| format!("expected number from 1 to {}", u16::MAX);
    text.parse().map_err(error)
}

fn seconds(text: &str) -> Result<Duration, String> {
    let seconds: f64 = text.parse().map_err(|_| "expected number of seconds")?;
    Duration::try_from_secs_f64(seconds).map_err(|_| "expected number of seconds".to_owned())
}

/// Returns the headline of a message in the middle of another one.
fn without_code(message: &str) -> String {
    let headline = message.split_once("]: ").map_or(message, |(_, text)| text);
    let mut characters = headline.chars();
    let first = characters.next().map(|c| c.to_ascii_lowercase());
    first.into_iter().chain(characters).collect()
}

/// Prints the help, the version or a usage error, and returns the exit code.
pub fn report(error: &clap::Error, console: &mut Console<'_>) -> u8 {
    if !error.use_stderr() {
        let is_written = console.text(&error.to_string(), true);
        return if is_written { 0 } else { 2 };
    }
    let mut text = format!("[usage error]: {}\n", headline(error));
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        text.push_str(&format!("{usage}\n"));
    } else if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        // clap gives the whole help as the text of this error.
        text.push_str(&format!("{}\n", Cli::command().render_usage()));
    }
    console.text(&text, false);
    2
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
            let command = context(ContextKind::InvalidSubcommand);
            format!("Unknown command `{command}`")
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            "Missing command".to_owned()
        }
        ErrorKind::MissingRequiredArgument => format!("Missing argument `{argument}`"),
        ErrorKind::ArgumentConflict => match context(ContextKind::PriorArg) {
            // clap reports a repeated option as a conflict with itself.
            prior if prior.is_empty() || prior == argument => {
                format!("Duplicate argument `{argument}`")
            }
            prior => format!("Unexpected argument `{argument}` with `{prior}`"),
        },
        ErrorKind::InvalidValue => format!("Missing value of `{argument}`"),
        ErrorKind::ValueValidation => {
            let reason = std::error::Error::source(error);
            let reason = reason.map(|source| format!(", {source}"));
            let reason = reason.unwrap_or_default();
            format!("Invalid value `{value}` of `{argument}`{reason}")
        }
        _ => "Invalid arguments".to_owned(),
    }
}
