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

use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use nf_app::{Recovery, Storage as _};
use nf_core::digest::Digest;
use nf_core::netlist::Directory;
use serde::{Deserialize, Serialize};

use crate::catalog::CatalogView;

/// File with the recent projects.
const RECENT: &str = "recent.json";
/// File with the choices of the user for the window.
const SETTINGS: &str = "settings.json";
/// Directory with the files per project: the unsaved texts, the directory of the last
/// build and what keeps a second editor away.
const RECOVERY: &str = "recovery";
/// Suffix of the file with the unsaved texts of a project.
const TEXTS: &str = "json";
/// Suffix of the file with the directory of the last build of a project.
const BUILD: &str = "build";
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

#[derive(Serialize, Deserialize)]
struct SettingsFile {
    catalog: CatalogView,
}

#[derive(Serialize, Deserialize)]
struct BuildFile {
    /// For a person who looks at the file.
    project: String,
    directory: PathBuf,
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

    /// Returns the view of the catalog that the user has chosen, else the default.
    pub fn catalog_view(&self) -> CatalogView {
        let Some(directory) = &self.0 else {
            return CatalogView::default();
        };
        let text = fs::read_to_string(directory.join(SETTINGS)).unwrap_or_default();
        let settings = serde_json::from_str(&text).ok();
        settings.map_or_else(CatalogView::default, |own: SettingsFile| own.catalog)
    }

    pub fn write_catalog_view(&self, catalog: CatalogView) -> Result<(), KeepError> {
        self.write(SETTINGS, &json(&SettingsFile { catalog }))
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

fn json(value: &impl Serialize) -> Vec<u8> {
    // The types have no maps with keys other than texts.
    serde_json::to_vec_pretty(value).expect("value has a JSON form")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Recovery {
        let json =
            format!(r#"{{"files": {{"a": {{"base": null, "text": {{"text": "{text}"}}}}}}}}"#);
        serde_json::from_str(&json).expect("JSON has the form")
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
