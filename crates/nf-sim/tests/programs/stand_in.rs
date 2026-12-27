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

//! Stand-in for the native firmware. The boot file of its image has the word
//! `act:` and what the program does. A directory `records` beside the program
//! takes the place of the word: its files are the output of the run. A run does
//! not end with a file `hang` among them that is empty or has its duration in
//! microseconds.
//!
//! With `records`, a directory `together` lets a run end only while another one
//! is there, and a directory `alone` makes that an error.

use std::io::{self, Write};
use std::process::{Command, exit};
use std::time::Duration;
use std::path::Path;
use std::{env, fs, thread};

/// Copies the files of a directory to another one that exists.
fn copy_files(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).expect("directory is readable") {
        let path = entry.expect("entry").path();
        let name = path.file_name().expect("file has a name");
        fs::copy(&path, to.join(name)).expect("file is copied");
    }
}

/// Waits up to a minute for the run of another process that comes here.
fn meet(directory: &Path) {
    if !directory.is_dir() {
        return;
    }
    fs::write(directory.join(std::process::id().to_string()), "").expect("file is written");
    for _ in 0..6000 {
        if fs::read_dir(directory).expect("directory is readable").count() > 1 {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("no other run");
}

/// Fails when another process is here at the same time.
fn exclude(directory: &Path) {
    if directory.is_dir() {
        fs::create_dir(directory.join("run")).expect("no other run");
        thread::sleep(Duration::from_millis(50));
        fs::remove_dir(directory.join("run")).expect("directory is there");
    }
}

/// Runs until the directory has a file `stop`, and answers with a file
/// `stopped`. Ends without an answer after a minute.
fn stay(directory: &Path) {
    for _ in 0..6000 {
        if directory.join("stop").exists() {
            fs::write(directory.join("stopped"), "").expect("file is written");
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn main() {
    if let Some(directory) = env::args_os().nth(1) {
        stay(Path::new(&directory));
        return;
    }
    let image = env::var("NODEFLIGHT_L1CONF").expect("image is named");
    let image = fs::read(image).expect("image is readable");
    let output = env::var("NODEFLIGHT_SIM_OUT").expect("output is named");
    let program = env::current_exe().expect("program has a path");
    let directory = program.parent().expect("program is in a directory");
    if directory.join("records").is_dir() {
        let inputs = env::var("NODEFLIGHT_SIM_IN").expect("input is named");
        copy_files(Path::new(&inputs), &directory.join("received"));
        copy_files(&directory.join("records"), Path::new(&output));
        let duration = env::var("NODEFLIGHT_SIM_DURATION_US").expect("duration is given");
        let hang = fs::read_to_string(directory.join("records/hang")).ok();
        if hang.is_some_and(|text| text.is_empty() || text == duration) {
            thread::sleep(Duration::from_secs(600));
        }
        meet(&directory.join("together"));
        exclude(&directory.join("alone"));
        return;
    }
    let text = String::from_utf8_lossy(&image);
    let (_, act) = text.split_once("act:").expect("image has an act");
    let act = act.split(|c: char| !c.is_ascii_lowercase()).next();
    let write = |name: &str| fs::write(format!("{output}/{name}"), name).expect("file is written");
    match act.expect("act has a name") {
        "finish" => {
            let mut variables: Vec<_> = env::vars().collect();
            variables.sort();
            for (name, value) in variables {
                println!("{name}={value}");
            }
            println!("{}", env::args().count());
            let inputs = env::var("NODEFLIGHT_SIM_IN").expect("input is named");
            let mut inputs: Vec<_> = fs::read_dir(inputs)
                .expect("input is a directory")
                .map(|entry| entry.expect("entry").path())
                .collect();
            inputs.sort();
            for path in inputs {
                println!("{}", path.display());
                let target = path.file_name().expect("file has a name");
                fs::copy(&path, format!("{output}/{}", target.display())).expect("file is copied");
            }
            write("notes.txt");
        }
        "fail" => {
            write("part.nfrec");
            eprintln!("warning\n[load error]: Stop at /int/boot.nfnet:0\n");
            exit(1);
        }
        "silent" => exit(7),
        "hang" => {
            write("part.nfrec");
            println!("started");
            thread::sleep(Duration::from_secs(600));
        }
        "crash" => std::process::abort(),
        // More than a pipe holds on both outputs, in turn.
        "flood" => {
            let line = [b'x'; 1023];
            for _ in 0..20_000 {
                for output in [&mut io::stdout() as &mut dyn Write, &mut io::stderr()] {
                    output.write_all(&line).expect("output is open");
                    output.write_all(b"\n").expect("output is open");
                }
            }
            println!("end of log");
            eprintln!("[io error]: End of flood");
            exit(1);
        }
        // A process that keeps the outputs open. The second line of the boot file
        // names its directory.
        "leave" => {
            let program = env::current_exe().expect("program has a path");
            let (_, directory) = text.split_once("directory:").expect("image has a directory");
            let directory = directory.lines().next().expect("directory has a name");
            println!("left");
            Command::new(program)
                .arg(directory)
                .spawn()
                .expect("program starts");
        }
        act => panic!("unknown act {act}"),
    }
}
