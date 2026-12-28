// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA's settings folder is its own. Before 28.1 it was Lemon Studio's or ML Studio's on a computer that had one: each
//! program changed what the other showed. Who used AQUILA there goes on with a copy of everything; who is new to it begins
//! with an empty folder. The other program's folder is only read.

use crate::{APP_NAME, SHARED};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The copy while it is being made, and what keeps a second start from making it too.
const MAKING: &str = ".aquila-profile";
const LOCK: &str = ".aquila-profile.lock";

/// Whether AQUILA was the last program to use the folder: each start writes down who it was.
pub(super) fn ours(folder: &Path) -> bool {
    fs::read_to_string(folder.join("startup-report.txt")).unwrap_or_default().lines()
        .find_map(|line| line.strip_prefix("executable=")).is_some_and(|program| program.to_ascii_lowercase().contains("aquila"))
}

/// Where the settings are now.
pub(super) fn folder(root: &Path) -> PathBuf {
    let (own, shared) = (root.join(APP_NAME), root.join(SHARED));
    if !own.exists() && ours(&shared) { shared } else { own }
}

/// More than this is not copied while somebody waits for the window: recordings can fill many gigabytes. On a Mac the copy
/// shares the disk's blocks with the original and takes no time and no room.
const MOST: u64 = if cfg!(target_os = "macos") { u64::MAX } else { 4 << 30 };

/// Takes AQUILA's settings out of the folder it shared. When it cannot, it goes on in that one.
pub(super) fn adopt(root: &Path) -> io::Result<()> { adopt_up_to(root, MOST) }

fn adopt_up_to(root: &Path, most: u64) -> io::Result<()> {
    let (own, shared) = (root.join(APP_NAME), root.join(SHARED));
    if own.exists() || !ours(&shared) { return Ok(()); }
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(root.join(LOCK))?;
    lock.lock()?;
    // One start at a time from here on, also to count: what another had just taken up would be missing or refused.
    let done = if own.exists() { Ok(()) } else {
        weight(&shared, most).and_then(|weight| if weight >= most { Ok(()) } else { copy_beside(root, &shared, &own) })
    };
    let _ = fs::remove_file(root.join(LOCK));
    done
}

/// A folder that was moved to another disk and linked has its copy there too.
fn copy_beside(root: &Path, shared: &Path, own: &Path) -> io::Result<()> {
    let real = fs::canonicalize(shared)?;
    let place = real.parent().unwrap_or(root);
    let making = place.join(MAKING);
    if making.exists() { fs::remove_dir_all(&making)?; }
    let made = copy(&real, &making).and_then(|()| {
        if fs::canonicalize(root)? == place { return fs::rename(&making, own); }
        let there = place.join(APP_NAME);
        fs::rename(&making, &there)?;
        link(&there, own)
    });
    if made.is_err() { let _ = fs::remove_dir_all(&making); }
    made
}

/// The bytes in `folder`, counted up to `most`.
fn weight(folder: &Path, most: u64) -> io::Result<u64> {
    let mut sum = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_file() { sum += entry.metadata()?.len(); }
        else if kind.is_dir() && linked(&entry.path()).is_none() { sum += weight(&entry.path(), most - sum)?; }
        if sum >= most { return Ok(most); }
    }
    Ok(sum)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (old, new) = (entry.path(), to.join(entry.file_name()));
        if let Some(target) = linked(&old) {
            // What it points to may be gone, or not be allowed to be linked again.
            let _ = link(&target, &new);
        } else if entry.file_type()?.is_dir() {
            copy(&old, &new)?;
        } else if entry.file_type()?.is_file() {
            fs::copy(&old, &new)?;
            // Backups are listed by their date.
            if let Ok(time) = entry.metadata().and_then(|m| m.modified()) {
                let _ = fs::OpenOptions::new().write(true).open(&new).and_then(|file| file.set_modified(time));
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn linked(path: &Path) -> Option<PathBuf> {
    // `get_target` opens what it is asked about for itself alone: nobody else can read an ordinary folder meanwhile.
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()).then(|| junction::get_target(path).ok())?
}
#[cfg(windows)]
fn link(target: &Path, at: &Path) -> io::Result<()> { junction::create(target, at) }
#[cfg(unix)]
fn linked(path: &Path) -> Option<PathBuf> { fs::read_link(path).ok() }
#[cfg(unix)]
fn link(target: &Path, at: &Path) -> io::Result<()> { std::os::unix::fs::symlink(target, at) }

#[cfg(test)]
mod tests {
    use super::*;

    struct Root(PathBuf);
    impl Root {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("aquila-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        /// A folder of settings, last used by `program`.
        fn used_by(&self, at: &str, program: &str) -> PathBuf {
            let folder = self.0.join(at);
            for (name, text) in [("settings.txt", "volume=7"), ("startup-report.txt", &*format!("version=1\nexecutable={program}\n")),
                ("Projects/Song.lmn", "a song"), ("Presets/ML Press/Mine.ospreset", "mine")]
            {
                let path = folder.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            folder
        }
    }
    impl Drop for Root {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    const AQUILA: &str = "/Applications/AQUILA.app/Contents/MacOS/lemonstudio";
    fn read(folder: &Path, name: &str) -> String { fs::read_to_string(folder.join(name)).unwrap() }
    fn names(root: &Root) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(&root.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort(); v
    }

    #[test]
    fn another_programs_settings_stay_its_own() {
        let root = Root::new("new");
        assert_eq!(folder(&root.0), root.0.join(APP_NAME));
        let theirs = root.used_by(SHARED, r"C:\Programs\ML Studio\lemonstudio.exe");
        adopt(&root.0).unwrap();
        assert_eq!(folder(&root.0), root.0.join(APP_NAME));
        assert_eq!(names(&root), [SHARED], "nothing made, moved or linked");
        assert_eq!(read(&theirs, "settings.txt"), "volume=7");
    }

    #[test]
    fn who_used_aquila_there_keeps_everything_and_so_does_the_other_program() {
        let root = Root::new("shared");
        let shared = root.used_by(SHARED, AQUILA);
        assert_eq!(folder(&root.0), shared, "until it has its own");
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::OpenOptions::new().write(true).open(shared.join("Projects/Song.lmn")).unwrap().set_modified(old).unwrap();
        // One left half made by a start that was cut off.
        fs::create_dir(root.0.join(MAKING)).unwrap();
        std::thread::scope(|scope| for _ in 0..4 { scope.spawn(|| adopt(&root.0).unwrap()); });
        let own = folder(&root.0);
        assert_eq!((own.as_path(), names(&root)), (&*root.0.join(APP_NAME), vec![APP_NAME.to_owned(), SHARED.to_owned()]));
        for name in ["settings.txt", "Projects/Song.lmn", "Presets/ML Press/Mine.ospreset"] {
            assert_eq!(read(&own, name), read(&shared, name));
        }
        assert_eq!(fs::metadata(own.join("Projects/Song.lmn")).unwrap().modified().unwrap(), old);
        fs::write(own.join("settings.txt"), "volume=9").unwrap();
        assert_eq!(read(&shared, "settings.txt"), "volume=7", "a copy, not a link");
    }

    #[test]
    fn a_folder_moved_to_another_disk_has_its_copy_there() {
        let (root, disk) = (Root::new("here"), Root::new("disk"));
        let there = disk.used_by(SHARED, AQUILA);
        link(&there, &root.0.join(SHARED)).unwrap();
        adopt(&root.0).unwrap();
        assert_eq!(read(&folder(&root.0), "Projects/Song.lmn"), "a song");
        assert_eq!(names(&disk), [APP_NAME, SHARED]);
        assert!(linked(&root.0.join(APP_NAME)).is_some());
    }

    #[test]
    fn without_a_copy_it_goes_on_where_it_was() {
        let root = Root::new("full");
        let shared = root.used_by(SHARED, AQUILA);
        adopt_up_to(&root.0, 20).unwrap();
        assert_eq!(folder(&root.0), shared, "too much to copy while somebody waits");
        // The place for the copy is taken by a file.
        fs::write(root.0.join(MAKING), "").unwrap();
        assert!(adopt(&root.0).is_err());
        assert_eq!(folder(&root.0), shared);
    }
}
