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

//! Files that the program keeps between runs, outside of any project.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use eframe::egui::ThemePreference;
use nf_app::{Recovery, Storage as _};
use nf_core::digest::Digest;
use nf_core::netlist::Directory;
use nf_device::connect::{PortInfo, PortKind, UsbDevice};
use nf_mcp::http::Token;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::arrangement::Arrangement;
use crate::catalog::CatalogView;

/// File with the recent projects.
const RECENT: &str = "recent.json";
/// File with the choices of the user for the window.
const SETTINGS: &str = "settings.json";
/// File with the token of the AI clients.
const TOKEN: &str = "client-token";
/// Suffix of the file with the last board of a project.
const BOARD: &str = "board";
/// Directory with the files per project: the unsaved texts, the directory of the last
/// build, the last board and what keeps a second editor away.
const RECOVERY: &str = "recovery";
/// Suffix of the file with the unsaved texts of a project.
const TEXTS: &str = "json";
/// Suffix of the file with the directory of the last build of a project.
const BUILD: &str = "build";
/// Port for AI clients until the user chooses another one. The system gives a port of this
/// range to no connection by itself.
const CLIENT_PORT: u16 = 17613;
/// Recent projects that the program remembers.
const MAX_RECENT: usize = 10;

/// State directory of the program. Without one, nothing is kept.
#[derive(Debug, Clone)]
pub struct Kept(Option<PathBuf>);

/// Project as the state directory knows it, the same for every path that led to it when
/// it was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectKey(PathBuf);

impl ProjectKey {
    pub fn of(project: &Path) -> Self {
        let resolved = fs::canonicalize(project).or_else(|_| std::path::absolute(project));
        Self(resolved.unwrap_or_else(|_| project.to_owned()))
    }

    /// Returns the path without symbolic links.
    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn digest(&self) -> Digest {
        Digest::of(self.0.as_os_str().as_encoded_bytes())
    }

    /// Returns the name of a file of the project in the state directory.
    fn file(&self, suffix: &str) -> String {
        format!("{RECOVERY}/{}.{suffix}", self.digest())
    }
}

/// Reason why a file is not kept. `Display` writes `[state error]:` and a
/// headline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepError {
    pub path: PathBuf,
    pub kind: io::ErrorKind,
}

impl fmt::Display for KeepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { path, kind } = self;
        write!(f, "[state error]: Cannot write {}, {kind}", path.display())
    }
}

/// Unsaved texts that an earlier run has left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftTexts {
    None,
    Found(Recovery),
    /// The file cannot be understood. It has another name now, given here, so that
    /// the next one does not overwrite it.
    Damaged(PathBuf),
}

/// Names of the settings in their file.
mod setting {
    pub const CATALOG: &str = "catalog";
    pub const CLIENT_PORT: &str = "client_port";
    pub const PANELS: &str = "panels";
    pub const THEME: &str = "theme";
}

/// Names of the themes in the settings.
#[derive(Serialize, Deserialize)]
#[serde(remote = "ThemePreference", rename_all = "lowercase")]
enum ThemeName {
    System,
    Light,
    Dark,
}

#[derive(Serialize, Deserialize)]
struct Theme(#[serde(with = "ThemeName")] ThemePreference);

#[derive(Serialize, Deserialize)]
struct BuildFile {
    /// For a person who looks at the file.
    project: String,
    directory: PathBuf,
}

/// Board that was connected last while a project was open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LastBoard {
    /// Port of a USB device with a serial number, at any path.
    Usb {
        serial: String,
        /// Tells the ports of the device apart, where the operating system gives it.
        interface: Option<u8>,
        path: PathBuf,
    },
    /// Whatever is at the port.
    Path(PathBuf),
}

impl LastBoard {
    pub fn of(port: &PortInfo) -> Self {
        let path = port.path.clone();
        match &port.kind {
            PortKind::Usb(UsbDevice {
                serial: Some(serial),
                interface,
                ..
            }) => Self::Usb {
                serial: serial.clone(),
                interface: *interface,
                path,
            },
            PortKind::Usb(_) | PortKind::Other => Self::Path(path),
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Usb { path, .. } | Self::Path(path) => path,
        }
    }

    /// Returns the ports that the board can be at, the last path first. There are several when
    /// the operating system gives no interfaces.
    pub fn candidates<'a>(&self, ports: &'a [PortInfo]) -> Vec<&'a PortInfo> {
        let is_board = |port: &&PortInfo| match (self, &port.kind) {
            (
                Self::Usb {
                    serial, interface, ..
                },
                PortKind::Usb(device),
            ) => {
                let interfaces = interface.zip(device.interface);
                device.serial.as_ref() == Some(serial) && interfaces.is_none_or(|(a, b)| a == b)
            }
            (Self::Usb { .. }, PortKind::Other) => false,
            // Another device can have the path by now.
            (Self::Path(path), _) => port.path == *path && port.usb_serial().is_none(),
        };
        let mut found: Vec<_> = ports.iter().filter(is_board).collect();
        found.sort_by_key(|port| port.path != self.path());
        found
    }

    /// Returns the port of the board; `None` when it is not there.
    pub fn find<'a>(&self, ports: &'a [PortInfo]) -> Option<&'a PortInfo> {
        self.candidates(ports).first().copied()
    }
}

#[derive(Serialize, Deserialize)]
struct BoardFile {
    /// For a person who looks at the file.
    project: String,
    board: LastBoard,
}

#[derive(Serialize, Deserialize)]
struct RecoveryFile {
    /// For a person who looks at the file.
    project: String,
    texts: Recovery,
}

impl Kept {
    pub fn new(directory: Option<PathBuf>) -> Self {
        Self(directory)
    }

    /// Returns the recent projects, the last one first.
    pub fn recent(&self) -> Vec<PathBuf> {
        let Some(directory) = &self.0 else {
            return Vec::new();
        };
        let text = fs::read_to_string(directory.join(RECENT)).unwrap_or_default();
        let paths: Vec<PathBuf> = serde_json::from_str(&text).unwrap_or_default();
        paths
    }

    /// Puts a project before the other recent ones. A path that is no Unicode text
    /// is not kept.
    pub fn add_recent(&self, project: &Path) -> Result<(), KeepError> {
        if project.to_str().is_none() {
            return Ok(());
        }
        let mut paths = self.recent();
        paths.retain(|path| path != project);
        paths.insert(0, project.to_owned());
        paths.truncate(MAX_RECENT);
        self.write(RECENT, &json(&paths))
    }

    /// Reads the settings by their names. Each value is checked by itself, so that a damaged
    /// one leaves the others.
    fn settings(&self) -> Map<String, Value> {
        let path = self.0.as_ref().map(|directory| directory.join(SETTINGS));
        let text = path.and_then(|path| fs::read_to_string(path).ok());
        let settings = text.and_then(|text| serde_json::from_str(&text).ok());
        settings.unwrap_or_default()
    }

    /// Returns a setting; `None` without a valid one.
    fn setting<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_value(self.settings().remove(name)?).ok()
    }

    /// Writes a setting. The others stay as they are in the file, where another editor can
    /// have written them.
    fn write_setting(&self, name: &str, value: impl Serialize) -> Result<(), KeepError> {
        let mut settings = self.settings();
        let value = serde_json::to_value(value).expect("setting has a JSON form");
        settings.insert(name.to_owned(), value);
        self.write(SETTINGS, &json(&settings))
    }

    /// Returns the view of the catalog that the user has chosen, else the default.
    pub fn catalog_view(&self) -> CatalogView {
        self.setting(setting::CATALOG).unwrap_or_default()
    }

    pub fn write_catalog_view(&self, catalog: CatalogView) -> Result<(), KeepError> {
        self.write_setting(setting::CATALOG, catalog)
    }

    /// Returns the theme that the user has chosen, else the default.
    pub fn theme(&self) -> ThemePreference {
        let theme = self.setting(setting::THEME);
        theme.map_or(ThemePreference::System, |Theme(theme)| theme)
    }

    pub fn write_theme(&self, theme: ThemePreference) -> Result<(), KeepError> {
        self.write_setting(setting::THEME, Theme(theme))
    }

    /// Returns the arrangement in which the user has left the panels.
    pub fn panels(&self) -> Option<Arrangement> {
        self.setting(setting::PANELS)
    }

    pub fn write_panels(&self, panels: &Arrangement) -> Result<(), KeepError> {
        self.write_setting(setting::PANELS, panels)
    }

    /// Returns the port for AI clients that the user has chosen, else the default.
    pub fn client_port(&self) -> u16 {
        self.setting(setting::CLIENT_PORT).unwrap_or(CLIENT_PORT)
    }

    pub fn write_client_port(&self, client_port: u16) -> Result<(), KeepError> {
        self.write_setting(setting::CLIENT_PORT, client_port)
    }

    /// Returns the token of the AI clients; `None` without a file that has one. A file that
    /// other users can read has none, since they can know it.
    pub fn token(&self) -> Option<Token> {
        let file = fs::File::open(self.0.as_ref()?.join(TOKEN)).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            if file.metadata().ok()?.permissions().mode() & 0o077 != 0 {
                return None;
            }
        }
        let mut text = String::new();
        // One byte more than a token tells a longer text apart.
        file.take(65).read_to_string(&mut text).ok()?;
        Token::parse(&text)
    }

    /// Returns the token of the AI clients, and makes one when there is none.
    pub fn token_or_new(&self) -> Result<Token, KeepError> {
        if let Some(token) = self.token() {
            return Ok(token);
        }
        self.renew_token()?;
        // Another editor can have made one at the same time, and the last file counts.
        self.token()
            .ok_or_else(|| self.token_error(io::ErrorKind::NotFound))
    }

    /// Writes another token in place of the present one, which ends to be valid in every
    /// editor.
    pub fn renew_token(&self) -> Result<(), KeepError> {
        let Some(directory) = &self.0 else {
            return Err(self.token_error(io::ErrorKind::NotFound));
        };
        let written = create_private(directory).and_then(|()| {
            let token = Token::random()?;
            write_private(&directory.join(TOKEN), token.reveal().as_bytes())
        });
        written.map_err(|error| self.token_error(error.kind()))
    }

    fn token_error(&self, kind: io::ErrorKind) -> KeepError {
        let directory = self.0.as_deref().unwrap_or(Path::new(""));
        KeepError {
            path: directory.join(TOKEN),
            kind,
        }
    }

    /// Returns the directory of the last build of a project.
    pub fn build_directory(&self, project: &ProjectKey) -> Option<PathBuf> {
        let path = self.0.as_ref()?.join(project.file(BUILD));
        let file: BuildFile = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        Some(file.directory)
    }

    /// Remembers the directory of a build. A path that is no Unicode text is not kept.
    pub fn write_build_directory(
        &self,
        project: &ProjectKey,
        directory: &Path,
    ) -> Result<(), KeepError> {
        if directory.to_str().is_none() {
            return Ok(());
        }
        let file = BuildFile {
            project: project.path().display().to_string(),
            directory: directory.to_owned(),
        };
        self.write(&project.file(BUILD), &json(&file))
    }

    /// Returns the board that was connected last with a project.
    pub fn last_board(&self, project: &ProjectKey) -> Option<LastBoard> {
        let path = self.0.as_ref()?.join(project.file(BOARD));
        let file: BoardFile = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        Some(file.board)
    }

    /// Remembers the board of a project. A path that is no Unicode text is not kept.
    pub fn write_last_board(
        &self,
        project: &ProjectKey,
        board: LastBoard,
    ) -> Result<(), KeepError> {
        if board.path().to_str().is_none() {
            return Ok(());
        }
        let file = BoardFile {
            project: project.path().display().to_string(),
            board,
        };
        self.write(&project.file(BOARD), &json(&file))
    }

    /// Writes the unsaved texts of a project in place of the last ones.
    pub fn write_texts(&self, project: &ProjectKey, texts: Recovery) -> Result<(), KeepError> {
        let file = RecoveryFile {
            project: project.path().display().to_string(),
            texts,
        };
        self.write(&project.file(TEXTS), &json(&file))
    }

    /// Removes the unsaved texts of a project.
    pub fn remove_texts(&self, project: &ProjectKey) -> Result<(), KeepError> {
        let Some(directory) = &self.0 else {
            return Ok(());
        };
        let path = directory.join(project.file(TEXTS));
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                let kind = error.kind();
                Err(KeepError { path, kind })
            }
            _ => Ok(()),
        }
    }

    /// Reads the unsaved texts of a project.
    pub fn left_texts(&self, project: &ProjectKey) -> LeftTexts {
        let Some(directory) = &self.0 else {
            return LeftTexts::None;
        };
        let path = directory.join(project.file(TEXTS));
        let Ok(bytes) = fs::read(&path) else {
            return LeftTexts::None;
        };
        match serde_json::from_slice::<RecoveryFile>(&bytes) {
            Ok(file) => LeftTexts::Found(file.texts),
            Err(_) => {
                let aside = path.with_extension("damaged");
                match fs::rename(&path, &aside) {
                    Ok(()) => LeftTexts::Damaged(aside),
                    Err(_) => LeftTexts::Damaged(path),
                }
            }
        }
    }

    /// Returns the path for a file of a project beside its unsaved texts, in a directory
    /// that exists; `None` when nothing can be kept.
    pub fn project_file(&self, project: &ProjectKey, suffix: &str) -> Option<PathBuf> {
        let path = self.0.as_ref()?.join(project.file(suffix));
        create_private(path.parent()?).ok()?;
        Some(path)
    }

    /// Writes a file at once: a crash leaves the old or the new content.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), KeepError> {
        let Some(directory) = &self.0 else {
            return Ok(());
        };
        let path = directory.join(name);
        let mut storage = Directory(directory.clone());
        let written = create_private(path.parent().unwrap_or(directory)).and_then(|()| {
            if path.exists() {
                storage.replace(name, bytes)
            } else {
                storage.create(name, bytes)
            }
        });
        written.map_err(|error| KeepError {
            path,
            kind: error.kind(),
        })
    }
}

/// Creates a directory that other users cannot read, since it gets texts of
/// projects.
fn create_private(directory: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)
}

/// Writes a file at once that other users cannot read at any time.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    // A crash can have left one, with any permissions.
    match fs::remove_file(&temporary) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temporary)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    let written = written.and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn json(value: &impl Serialize) -> Vec<u8> {
    // The types have no maps with keys other than texts.
    serde_json::to_vec_pretty(value).expect("value has a JSON form")
}

#[cfg(test)]
mod tests {
    use nf_device::connect::{PortKind, UsbDevice};

    use super::*;

    fn texts(text: &str) -> Recovery {
        let json =
            format!(r#"{{"files": {{"a": {{"base": null, "text": {{"text": "{text}"}}}}}}}}"#);
        serde_json::from_str(&json).expect("JSON has the form")
    }

    #[test]
    fn a_board_is_found_by_its_serial_number() {
        let port_at = |path: &str, serial: Option<&str>, interface| PortInfo {
            path: PathBuf::from(path),
            kind: serial.map_or(PortKind::Other, |serial| {
                PortKind::Usb(UsbDevice {
                    vendor_id: 1,
                    product_id: 2,
                    manufacturer: None,
                    product: None,
                    serial: Some(serial.to_owned()),
                    interface,
                })
            }),
        };
        let port = |path: &str, serial: Option<&str>| port_at(path, serial, None);
        let find = |last: &PortInfo, ports: &[PortInfo]| {
            let found = LastBoard::of(last).find(ports).cloned();
            found.map(|port| port.path.display().to_string())
        };
        let found = |path: &str| Some(path.to_owned());
        let board = port("/dev/a", Some("1"));
        assert_eq!(find(&board, &[port("/dev/b", Some("1"))]), found("/dev/b"));
        assert_eq!(find(&board, &[port("/dev/a", Some("2"))]), None);
        assert_eq!(find(&board, &[port("/dev/a", None)]), None);
        // A device with two ports.
        let both = [port("/dev/0", Some("1")), port("/dev/a", Some("1"))];
        assert_eq!(find(&board, &both), found("/dev/a"));
        let [zero, two] = [0, 2].map(|interface| port_at("/dev/a", Some("1"), Some(interface)));
        assert_eq!(find(&zero, std::slice::from_ref(&two)), None);
        let swapped = [two, port_at("/dev/b", Some("1"), Some(0))];
        assert_eq!(find(&zero, &swapped), found("/dev/b"));
        assert_eq!(find(&zero, &both), found("/dev/a"));
        let uart = port("/dev/s", None);
        assert_eq!(find(&uart, &[port("/dev/t", None)]), None);
        assert_eq!(find(&uart, &[port("/dev/s", Some("1"))]), None);
        assert_eq!(find(&uart, std::slice::from_ref(&uart)), found("/dev/s"));
    }

    #[test]
    fn a_project_has_its_last_board() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        let [a, b] = ["/p/a.nfproj", "/p/b.nfproj"].map(|path| ProjectKey::of(Path::new(path)));
        assert_eq!(kept.last_board(&a), None);
        let usb = LastBoard::Usb {
            serial: "1".to_owned(),
            interface: Some(2),
            path: "/dev/a".into(),
        };
        for board in [LastBoard::Path("/dev/s".into()), usb] {
            let written = kept.write_last_board(&a, board.clone());
            written.expect("directory is writable");
            assert_eq!(kept.last_board(&a), Some(board));
        }
        assert_eq!(kept.last_board(&b), None);
        fs::write(directory.path().join(a.file(BOARD)), "{").expect("file is writable");
        assert_eq!(kept.last_board(&a), None);
    }

    #[test]
    fn recent_projects_are_unique_and_limited() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().join("new")));
        assert_eq!(kept.recent(), Vec::<PathBuf>::new());
        for index in 0..12 {
            let path = PathBuf::from(format!("/p/{index}.nfproj"));
            kept.add_recent(&path).expect("directory is writable");
        }
        kept.add_recent(Path::new("/p/5.nfproj"))
            .expect("directory is writable");
        let recent = kept.recent();
        assert_eq!(recent.len(), MAX_RECENT);
        assert_eq!(recent[0], Path::new("/p/5.nfproj"));
        assert_eq!(recent[1], Path::new("/p/11.nfproj"));
        fs::write(directory.path().join("new").join(RECENT), "{").expect("file is writable");
        assert_eq!(kept.recent(), Vec::<PathBuf>::new());
    }

    #[test]
    fn the_view_of_the_catalog_is_kept() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().join("new")));
        let path = directory.path().join("new").join(SETTINGS);
        assert_eq!(kept.catalog_view(), CatalogView::List);
        assert!(!path.exists());
        for view in [CatalogView::Blocks, CatalogView::List, CatalogView::Blocks] {
            kept.write_catalog_view(view)
                .expect("directory is writable");
            assert_eq!(kept.catalog_view(), view);
        }
        for damaged in ["", "{", "[]", r#"{"catalog": "tiles"}"#] {
            fs::write(&path, damaged).expect("file is writable");
            assert_eq!(kept.catalog_view(), CatalogView::List, "{damaged}");
        }
        kept.write_catalog_view(CatalogView::Blocks)
            .expect("a damaged file gives way");
        assert_eq!(kept.catalog_view(), CatalogView::Blocks);
        // A file stands where the directory has to be.
        let kept = Kept::new(Some(path));
        let error = kept.write_catalog_view(CatalogView::List);
        let error = error.expect_err("directory cannot exist").to_string();
        assert!(error.starts_with("[state error]: Cannot write "), "{error}");
    }

    #[test]
    fn the_settings_do_not_overwrite_each_other() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        assert_eq!(kept.client_port(), CLIENT_PORT);
        kept.write_client_port(2000).expect("directory is writable");
        kept.write_catalog_view(CatalogView::Blocks)
            .expect("directory is writable");
        assert_eq!(kept.client_port(), 2000);
        kept.write_client_port(2001).expect("directory is writable");
        assert_eq!(kept.catalog_view(), CatalogView::Blocks);
        // A file from before the port has its other settings.
        let path = directory.path().join(SETTINGS);
        fs::write(path, r#"{"catalog": "blocks"}"#).expect("file is writable");
        assert_eq!(kept.catalog_view(), CatalogView::Blocks);
        assert_eq!(kept.client_port(), CLIENT_PORT);
    }

    #[test]
    fn a_damaged_setting_leaves_the_others() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        let path = directory.path().join(SETTINGS);
        assert_eq!(kept.theme(), ThemePreference::System);
        assert_eq!(kept.panels(), None);
        let text = |[catalog, port, theme, panels]: [&str; 4]| {
            format!(
                r#"{{"catalog": {catalog}, "client_port": {port}, "theme": {theme}, "panels": {panels}}}"#
            )
        };
        let valid = [r#""blocks""#, "2000", r#""light""#, r#""graphs""#];
        for damaged in 0..=valid.len() {
            let mut values = valid;
            if let Some(value) = values.get_mut(damaged) {
                *value = r#"{"row": []}"#;
            }
            fs::write(&path, text(values)).expect("file is writable");
            let is_whole = |index| index != damaged;
            let expected = (
                if is_whole(0) {
                    CatalogView::Blocks
                } else {
                    CatalogView::List
                },
                if is_whole(1) { 2000 } else { CLIENT_PORT },
                if is_whole(2) {
                    ThemePreference::Light
                } else {
                    ThemePreference::System
                },
                is_whole(3),
            );
            let present = || {
                let panels = kept.panels().is_some();
                (
                    kept.catalog_view(),
                    kept.client_port(),
                    kept.theme(),
                    panels,
                )
            };
            assert_eq!(present(), expected, "{damaged}");
            // A write of another setting leaves the damaged one to its owner.
            let other = if damaged == 2 { "client_port" } else { "theme" };
            let written = match other {
                "theme" => kept.write_theme(ThemePreference::Light),
                _ => kept.write_client_port(2000),
            };
            written.expect("directory is writable");
            assert_eq!(present(), expected, "{damaged}");
        }
    }

    #[test]
    fn the_themes_have_stable_names() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        for (theme, name) in [
            (ThemePreference::System, "system"),
            (ThemePreference::Light, "light"),
            (ThemePreference::Dark, "dark"),
        ] {
            kept.write_theme(theme).expect("directory is writable");
            assert_eq!(kept.theme(), theme);
            assert_eq!(kept.settings()[setting::THEME], name);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_token_is_private() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("directory is new");
        let state = directory.path().join("new");
        let kept = Kept::new(Some(state.clone()));
        assert!(kept.token().is_none());
        let first = kept.token_or_new().expect("directory is writable");
        let path = state.join(TOKEN);
        let mode = |path: &Path| {
            let metadata = fs::metadata(path).expect("file exists");
            metadata.permissions().mode() & 0o777
        };
        assert_eq!((mode(&path), mode(&state)), (0o600, 0o700));
        let again = kept.token_or_new().expect("file is readable");
        assert!(again.matches(&first));
        kept.renew_token().expect("directory is writable");
        let second = kept.token().expect("file has a token");
        assert!(!second.matches(&first));
        assert_eq!(mode(&path), 0o600);
        // Nothing else is left behind.
        assert_eq!(fs::read_dir(&state).expect("directory exists").count(), 1);
        // Others can have read it.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("file is ours");
        assert!(kept.token().is_none());
        let third = kept.token_or_new().expect("directory is writable");
        assert!(!third.matches(&second));
        assert_eq!(mode(&path), 0o600);
        fs::write(&path, format!("{}0", third.reveal())).expect("file is writable");
        assert!(kept.token().is_none());
    }

    #[test]
    fn a_token_that_cannot_be_kept_is_an_error() {
        let directory = tempfile::tempdir().expect("directory is new");
        let file = directory.path().join("file");
        fs::write(&file, "").expect("directory is writable");
        for place in [None, Some(file)] {
            let error = Kept::new(place).token_or_new().expect_err("no directory");
            let text = error.to_string();
            assert!(text.starts_with("[state error]: Cannot write "), "{text}");
            assert!(text.contains(TOKEN), "{text}");
        }
    }

    #[test]
    fn texts_belong_to_their_project() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        let key = |path| ProjectKey::of(Path::new(path));
        let (a, b) = (&key("/none/a.nfproj"), &key("/none/b.nfproj"));
        kept.write_texts(a, texts("one"))
            .expect("directory is writable");
        kept.write_texts(a, texts("two"))
            .expect("directory is writable");
        assert_eq!(kept.left_texts(a), LeftTexts::Found(texts("two")));
        assert_eq!(kept.left_texts(b), LeftTexts::None);
        kept.remove_texts(a).expect("file can go");
        kept.remove_texts(a).expect("missing file is no error");
        assert_eq!(kept.left_texts(a), LeftTexts::None);
    }

    #[test]
    fn the_directory_of_a_build_belongs_to_its_project() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        let key = |path| ProjectKey::of(Path::new(path));
        let (a, b) = (&key("/none/a.nfproj"), &key("/none/b.nfproj"));
        for target in ["/none/build", "/none/other"] {
            kept.write_build_directory(a, Path::new(target))
                .expect("directory is writable");
            assert_eq!(kept.build_directory(a), Some(PathBuf::from(target)));
        }
        assert_eq!(kept.build_directory(b), None);
        assert_eq!(kept.left_texts(a), LeftTexts::None);
        fs::write(directory.path().join(a.file(BUILD)), "{").expect("file is writable");
        assert_eq!(kept.build_directory(a), None);
        assert_eq!(Kept::new(None).build_directory(a), None);
    }

    #[test]
    fn a_damaged_file_goes_aside() {
        let directory = tempfile::tempdir().expect("directory is new");
        let kept = Kept::new(Some(directory.path().to_owned()));
        let project = &ProjectKey::of(Path::new("/none/a.nfproj"));
        kept.write_texts(project, texts("one"))
            .expect("directory is writable");
        let path = directory.path().join(project.file(TEXTS));
        fs::write(&path, "{\"project\": ").expect("file is writable");
        let LeftTexts::Damaged(aside) = kept.left_texts(project) else {
            panic!("file is damaged");
        };
        assert!(aside.exists() && !path.exists());
        assert_eq!(kept.left_texts(project), LeftTexts::None);
    }

    #[test]
    fn a_missing_directory_keeps_nothing() {
        let kept = Kept::new(None);
        let project = Path::new("/none/a.nfproj");
        assert_eq!(kept.add_recent(project), Ok(()));
        assert_eq!(kept.write_catalog_view(CatalogView::Blocks), Ok(()));
        assert_eq!(kept.catalog_view(), CatalogView::List);
        let project = &ProjectKey::of(project);
        assert_eq!(kept.write_texts(project, texts("one")), Ok(()));
        assert_eq!(kept.left_texts(project), LeftTexts::None);
    }
}
