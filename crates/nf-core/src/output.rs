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

//! Directory that a program fills with its output.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use nf_kdl::Shown;

use crate::compile::{MANIFEST_FILE, OutputFile};
use crate::model::{Manifest, SourceFile};

/// Suffix of a file of the next output until all of them are written.
const NEXT: &str = ".new";
/// Suffix of the manifest of an earlier output while its netlists are replaced.
const LAST: &str = ".old";

/// Directory that was missing or empty when it was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDirectory {
    path: PathBuf,
    exists: bool,
}

impl OutputDirectory {
    /// Checks that `path` is missing or an empty directory, so that no file of
    /// an earlier build mixes with the output. The error is the text to print.
    pub fn check(path: &Path) -> Result<Self, String> {
        let shown = path.display().to_string();
        let exists = match fs::read_dir(path) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    let shown = Shown(&shown);
                    return Err(format!(
                        "[output error]: Expected empty directory, found files in {shown}"
                    ));
                }
                true
            }
            // `symlink_metadata`: a broken link is no missing directory.
            Err(_) if fs::symlink_metadata(path).is_err() => false,
            Err(error) => {
                let shown = Shown(&shown);
                return Err(format!(
                    "[io error]: Cannot read directory {shown}: {error}"
                ));
            }
        };
        Ok(Self {
            path: path.to_owned(),
            exists,
        })
    }

    /// Creates the directory if it is missing, for subdirectories in it. The
    /// error is the text to print.
    pub fn create(self) -> Result<Self, String> {
        if !self.exists {
            fs::create_dir(&self.path).map_err(|error| cannot_write(&self.path, &error))?;
        }
        Ok(Self {
            path: self.path,
            exists: true,
        })
    }

    /// Returns a new directory `name` in a directory that exists.
    pub fn subdirectory(&self, name: &str) -> Self {
        Self {
            path: self.path.join(name),
            exists: false,
        }
    }

    /// Writes the files in their order. After a failure, removes what it
    /// has written. The error is the text to print.
    pub fn write(&self, files: &[OutputFile]) -> Result<(), String> {
        self.write_with(files, &[])
    }

    /// Writes files as [`Self::write`], then copies of the files at `sources` under their
    /// names, without holding one in memory.
    pub fn write_with(&self, files: &[OutputFile], sources: &[PathBuf]) -> Result<(), String> {
        if !self.exists {
            fs::create_dir(&self.path).map_err(|error| cannot_write(&self.path, &error))?;
        }
        let mut created = Vec::new();
        for file in files {
            let path = self.path.join(&file.name);
            if let Err(error) = write_new(&path, &file.bytes, &mut created) {
                self.remove(&created);
                return Err(cannot_write(&path, &error));
            }
        }
        for source in sources {
            let path = self.path.join(source.file_name().unwrap_or_default());
            if let Err(error) = copy_new(source, &path, &mut created) {
                self.remove(&created);
                return Err(cannot_write(&path, &error));
            }
        }
        Ok(())
    }

    /// Removes the files `created`, and the directory if this program made it.
    /// The first error is the one to report, so failures are ignored.
    fn remove(&self, created: &[PathBuf]) {
        for path in created {
            let _ = fs::remove_file(path);
        }
        if !self.exists {
            let _ = fs::remove_dir(&self.path);
        }
    }
}

/// Directory for a build, by what it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildDirectory {
    Free(OutputDirectory),
    /// A build replaces the files, once the user agrees.
    Earlier(EarlierOutput),
}

impl BuildDirectory {
    /// Reads what `path` has. A directory with a file that is not from a build is an error.
    /// The error is the text to print.
    pub fn read(path: &Path) -> Result<Self, String> {
        match EarlierOutput::find(path) {
            Some(earlier) => Ok(Self::Earlier(earlier)),
            None => OutputDirectory::check(path).map(Self::Free),
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Free(directory) => &directory.path,
            Self::Earlier(earlier) => &earlier.path,
        }
    }

    /// Writes the files of a build, in place of those of an earlier one. The error is the
    /// text to print.
    pub fn write(&self, files: &[OutputFile]) -> Result<(), String> {
        match self {
            Self::Free(directory) => directory.write(files),
            Self::Earlier(earlier) => earlier.replace(files),
        }
    }
}

/// Directory with the output of an earlier build and nothing else.
///
/// The files are the manifest and the netlists that it lists, and those that an
/// interrupted [`replace`](Self::replace) has left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierOutput {
    path: PathBuf,
    files: BTreeSet<String>,
}

impl EarlierOutput {
    /// Returns the output in a directory; `None` when it has another file, or no manifest.
    fn find(path: &Path) -> Option<Self> {
        let mut files = BTreeSet::new();
        for entry in fs::read_dir(path).ok()? {
            let entry = entry.ok()?;
            // A link to a file is none of a build.
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            files.insert(entry.file_name().into_string().ok()?);
        }
        let manifests = [MANIFEST_FILE.to_owned(), next(MANIFEST_FILE), last()];
        let mut netlists = BTreeSet::new();
        for name in manifests.iter().filter(|name| files.contains(*name)) {
            netlists.extend(listed(path, name).unwrap_or_default());
        }
        let is_known = |file: &String| {
            let netlist = file.strip_suffix(NEXT).unwrap_or(file);
            manifests.contains(file) || netlists.contains(netlist)
        };
        // Without a manifest that can be read, no netlist is known.
        let is_output = !netlists.is_empty() && files.iter().all(is_known);
        is_output.then(|| Self {
            path: path.to_owned(),
            files,
        })
    }

    /// Returns the names of the files, sorted.
    pub fn files(&self) -> impl ExactSizeIterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    /// Replaces the output. The error is the text to print.
    ///
    /// The earlier output stays as it is until every new file is written under another
    /// name. From then on until the end, the directory has no [`MANIFEST_FILE`], so an
    /// interruption leaves nothing that looks complete, and [`BuildDirectory::read`] still
    /// knows the directory.
    fn replace(&self, files: &[OutputFile]) -> Result<(), String> {
        // Others can have changed the directory since the user agreed.
        if Self::find(&self.path).as_ref() != Some(self) {
            let shown = self.path.display().to_string();
            let shown = Shown(&shown);
            return Err(format!(
                "[output error]: Changed files in {shown}, not replaced"
            ));
        }
        if !self.files.contains(MANIFEST_FILE) {
            // An interrupted build has left no output that is worth keeping.
            self.remove(self.netlists())?;
            self.remove(self.files().filter(|name| !is_netlist(name)))?;
            let directory = OutputDirectory {
                path: self.path.clone(),
                exists: true,
            };
            return directory.write(files);
        }
        self.remove(self.netlists().filter(|name| name.ends_with(NEXT)))?;
        let left = [next(MANIFEST_FILE), last()];
        self.remove(self.files().filter(|name| left.iter().any(|l| l == name)))?;

        // The manifest comes first, since it tells which other files are from a build.
        let (manifests, netlists): (Vec<_>, Vec<_>) =
            files.iter().partition(|file| file.name == MANIFEST_FILE);
        let mut created = Vec::new();
        for file in manifests.iter().chain(&netlists) {
            let path = self.path.join(next(&file.name));
            if let Err(error) = write_new(&path, &file.bytes, &mut created) {
                for path in created.iter().rev() {
                    let _ = fs::remove_file(path);
                }
                return Err(cannot_write(&path, &error));
            }
        }
        self.rename(MANIFEST_FILE, &last())?;
        for file in &netlists {
            self.rename(&next(&file.name), &file.name)?;
        }
        let is_new = |name: &str| netlists.iter().any(|file| file.name == name);
        let gone = self.netlists().filter(|name| !name.ends_with(NEXT));
        self.remove(gone.filter(|name| !is_new(name)))?;
        for file in &manifests {
            self.rename(&next(&file.name), &file.name)?;
        }
        self.remove([last().as_str()].into_iter())
    }

    /// Returns the files that are no manifest.
    fn netlists(&self) -> impl Iterator<Item = &str> {
        self.files().filter(|name| is_netlist(name))
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        let to = self.path.join(to);
        fs::rename(self.path.join(from), &to).map_err(|error| cannot_write(&to, &error))
    }

    fn remove<'a>(&self, names: impl Iterator<Item = &'a str>) -> Result<(), String> {
        for name in names {
            let path = self.path.join(name);
            fs::remove_file(&path).map_err(|error| {
                let path = path.display().to_string();
                format!("[io error]: Cannot remove {}: {error}", Shown(&path))
            })?;
        }
        Ok(())
    }
}

fn next(name: &str) -> String {
    format!("{name}{NEXT}")
}

/// Returns the name of the manifest of an earlier output while it is replaced.
fn last() -> String {
    format!("{MANIFEST_FILE}{LAST}")
}

fn is_netlist(name: &str) -> bool {
    !name.starts_with(MANIFEST_FILE)
}

/// Returns the names of the netlists that a manifest lists.
fn listed(directory: &Path, manifest: &str) -> Option<Vec<String>> {
    let file = SourceFile {
        name: manifest.to_owned(),
        bytes: fs::read(directory.join(manifest)).ok()?,
    };
    let manifest = Manifest::parse(&file).ok()?;
    let files = manifest.files.iter().map(|file| file.path.as_str());
    let names = files.map(|path| path.rsplit('/').next().unwrap_or_default().to_owned());
    Some(names.collect())
}

fn cannot_write(path: &Path, error: &io::Error) -> String {
    let path = path.display().to_string();
    format!("[io error]: Cannot write {}: {error}", Shown(&path))
}

/// Writes a file that does not exist, and adds it to `created` as soon as it
/// does.
fn write_new(path: &Path, bytes: &[u8], created: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut file = create_new(path, created)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Copies a file as [`write_new`] writes one.
fn copy_new(source: &Path, path: &Path, created: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut source = File::open(source)?;
    let mut file = create_new(path, created)?;
    io::copy(&mut source, &mut file)?;
    file.sync_all()
}

fn create_new(path: &Path, created: &mut Vec<PathBuf>) -> io::Result<File> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    created.push(path.to_owned());
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::{BuildDirectory, EarlierOutput, OutputDirectory, OutputFile};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_failed_write_leaves_nothing() {
        let name = format!("nf-core-failed-write-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::create_dir_all(&root).expect("directory is writable");
        let file = |name: &str| OutputFile {
            name: name.to_owned(),
            bytes: b"a".to_vec(),
        };
        // The second file of the name cannot be created.
        let files = [file("a"), file("b"), file("a")];

        let missing = root.join("missing");
        let directory = OutputDirectory::check(&missing).expect("directory is missing");
        assert!(directory.write(&files).is_err());
        assert!(!missing.exists());

        let empty = root.join("empty");
        fs::create_dir(&empty).expect("directory is writable");
        let directory = OutputDirectory::check(&empty).expect("directory is empty");
        // A file that another program adds stays.
        fs::write(empty.join("c"), "c").expect("file is written");
        assert!(directory.write(&files).is_err());
        let left = fs::read_dir(&empty).expect("directory exists");
        assert_eq!(left.count(), 1);

        // A source that is missing fails after the files are written.
        let sources = [root.join("source"), root.join("none")];
        fs::write(&sources[0], "s").expect("file is written");
        assert!(directory.write_with(&files[..2], &sources).is_err());
        assert_eq!(fs::read_dir(&empty).expect("directory exists").count(), 1);

        let written = directory.write_with(&files[..2], &sources[..1]);
        written.expect("files are written");
        assert_eq!(fs::read(empty.join("source")).expect("file exists"), b"s");
        assert_eq!(fs::read(empty.join("b")).expect("file exists"), b"a");
        assert!(OutputDirectory::check(&empty).is_err());
        assert!(OutputDirectory::check(&empty.join("b")).is_err());

        let directory = OutputDirectory::check(&missing).expect("directory is missing");
        let directory = directory.create().expect("directory is created");
        let inner = directory.subdirectory("inner");
        assert!(inner.write(&files).is_err());
        assert!(missing.exists() && !missing.join("inner").exists());
        inner.write(&files[..2]).expect("files are written");
        directory.write(&files[..1]).expect("file is written");
        assert_eq!(
            fs::read(missing.join("inner/b")).expect("file exists"),
            b"a"
        );
        // A directory of another program is not taken over.
        fs::create_dir(missing.join("other")).expect("directory is writable");
        assert!(directory.subdirectory("other").write(&files[..1]).is_err());
        assert!(missing.join("other").exists());
        fs::remove_dir_all(&root).expect("directory is writable");
    }

    fn scratch(name: &str) -> PathBuf {
        let name = format!("nf-core-{name}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("directory is writable");
        root
    }

    /// Returns an output with these stages. `mark` is in every file.
    fn output(stages: &[&str], mark: char) -> Vec<OutputFile> {
        let digest = "0".repeat(64);
        let mut manifest = format!(
            "nodeflight-manifest version=1 // {mark}\nproject a\ntool nfbuild version=\"0.1.0\"\n\
             catalog deployment=a firmware-commit=\"{}\" build-id=\"{}\"\n\
             config-digest \"sha256:{digest}\"\nparam-digest \"sha256:{digest}\"\n",
            "0".repeat(40),
            "0".repeat(40),
        );
        let mut files = Vec::new();
        for name in ["main", "vars"].iter().chain(stages) {
            manifest += &format!("file \"/ext/nf/{name}.nfnet\" sha256=\"{digest}\"\n");
            files.push(OutputFile {
                name: format!("{name}.nfnet"),
                bytes: format!("{name} {mark}").into_bytes(),
            });
        }
        manifest += &format!("source \"a.nfproj\" sha256=\"{digest}\"\n");
        files.push(OutputFile {
            name: "main.nfman".to_owned(),
            bytes: manifest.into_bytes(),
        });
        files
    }

    fn put(directory: &Path, files: &[OutputFile]) {
        for file in files {
            fs::write(directory.join(&file.name), &file.bytes).expect("directory is writable");
        }
    }

    fn content(directory: &Path) -> BTreeMap<String, Vec<u8>> {
        let entries = fs::read_dir(directory).expect("directory exists");
        let entries = entries.map(|entry| {
            let path = entry.expect("entry is readable").path();
            let name = path.file_name().and_then(|name| name.to_str());
            let name = name.expect("file has a name").to_owned();
            (name, fs::read(&path).unwrap_or_default())
        });
        entries.collect()
    }

    fn expected(files: &[OutputFile]) -> BTreeMap<String, Vec<u8>> {
        let files = files.iter();
        files.map(|f| (f.name.clone(), f.bytes.clone())).collect()
    }

    fn earlier(directory: &Path) -> EarlierOutput {
        match BuildDirectory::read(directory) {
            Ok(BuildDirectory::Earlier(earlier)) => earlier,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_earlier_output_is_replaced() {
        let root = scratch("replaced");
        let (old, new) = (output(&["a", "b"], '1'), output(&["b", "c"], '2'));
        put(&root, &old);
        earlier(&root).replace(&new).expect("output is replaced");
        assert_eq!(content(&root), expected(&new));
        fs::remove_dir_all(&root).expect("directory is writable");
    }

    #[test]
    fn a_directory_with_another_file_is_no_earlier_output() {
        let root = scratch("foreign");
        let old = output(&["a"], '1');
        for other in [
            "notes.txt",
            "other.nfnet",
            "other.nfnet.new",
            "main.nfman.bak",
        ] {
            put(&root, &old);
            fs::write(root.join(other), "x").expect("directory is writable");
            let error = BuildDirectory::read(&root).expect_err(other);
            assert!(error.starts_with("[output error]: Expected empty directory"));
            fs::remove_file(root.join(other)).expect("file is there");
        }
        fs::create_dir(root.join("vars.nfnet.new")).expect("directory is writable");
        assert!(BuildDirectory::read(&root).is_err());
        fs::remove_dir(root.join("vars.nfnet.new")).expect("directory is there");
        for manifest in ["", "nodeflight-manifest version=1\n"] {
            fs::write(root.join("main.nfman"), manifest).expect("directory is writable");
            assert!(BuildDirectory::read(&root).is_err());
        }
        // A file that comes after the question stops the build.
        put(&root, &old);
        let seen = earlier(&root);
        fs::write(root.join("notes.txt"), "x").expect("directory is writable");
        let before = content(&root);
        let error = seen.replace(&old).expect_err("directory has changed");
        assert!(error.starts_with("[output error]: Changed files in "));
        assert_eq!(content(&root), before);
        fs::remove_dir_all(&root).expect("directory is writable");
    }

    #[test]
    fn a_failed_replacement_keeps_the_earlier_output() {
        let root = scratch("kept");
        let old = output(&["a"], '1');
        put(&root, &old);
        let mut new = output(&["b"], '2');
        // The second file of the name cannot be created.
        new.push(new[0].clone());
        let error = earlier(&root).replace(&new).expect_err("name is taken");
        assert!(error.contains("main.nfnet.new"), "{error}");
        assert_eq!(content(&root), expected(&old));
        fs::remove_dir_all(&root).expect("directory is writable");
    }

    #[test]
    fn an_interrupted_replacement_goes_on_with_the_next_build() {
        let (old, new) = (output(&["a", "b"], '1'), output(&["b", "c"], '2'));
        let third = output(&["d"], '3');
        // Every step of a replacement, as the files that it leaves.
        let mut state = expected(&old);
        let mut states = vec![state.clone()];
        let manifest = "main.nfman";
        let mut order: Vec<&OutputFile> = new.iter().collect();
        order.rotate_right(1);
        assert_eq!(order[0].name, manifest);
        for file in &order {
            state.insert(super::next(&file.name), file.bytes.clone());
            states.push(state.clone());
        }
        let mut rename = |from: String, to: String| {
            let bytes = state.remove(&from).expect("file is there");
            state.insert(to, bytes);
            states.push(state.clone());
        };
        rename(manifest.to_owned(), super::last());
        for file in &order[1..] {
            rename(super::next(&file.name), file.name.clone());
        }
        state.remove("a.nfnet");
        states.push(state.clone());
        let bytes = state.remove("main.nfman.new").expect("file is there");
        state.insert(manifest.to_owned(), bytes);
        states.push(state);

        for (step, state) in states.iter().enumerate() {
            let root = scratch(&format!("interrupted-{step}"));
            for (name, bytes) in state {
                fs::write(root.join(name), bytes).expect("directory is writable");
            }
            // A manifest means that one of the two outputs is complete.
            if state.contains_key(manifest) {
                let whole = [&old, &new].into_iter().any(|output| {
                    let mut files = output.iter();
                    files.all(|file| state.get(&file.name) == Some(&file.bytes))
                });
                assert!(whole, "{step}");
            }
            earlier(&root).replace(&third).expect("output is replaced");
            assert_eq!(content(&root), expected(&third), "{step}");
            fs::remove_dir_all(&root).expect("directory is writable");
        }
        assert_eq!(states.len(), 13);
    }
}
