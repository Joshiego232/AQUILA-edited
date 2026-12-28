// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Where AQUILA keeps its own files: settings, the remembered theme and design, presets, browser folders.
//!
//! One folder per user, shared by the application and its own plugins (a plugin runs in its own module and reads the
//! theme from here itself):
//!
//! - Windows: `%APPDATA%\AQUILA`
//! - macOS: `~/Library/Application Support/AQUILA`
//! - Linux and other Unix: `$XDG_CONFIG_HOME/AQUILA`, else `~/.config/AQUILA`
//!
//! `OPENSTUDIO_USER_DIR` overrides the folder on every platform. Targets without a file system (the web) have none.

use std::path::PathBuf;

pub mod control_input;

#[cfg(any(windows, unix))]
mod own_profile;

pub const APP_NAME: &str = "AQUILA";
pub const PREVIEW_NAME: &str = "AQUILA Public Preview";
const DEVELOPMENT_EXE: &str = "ML Studio Development";
/// The folder that AQUILA had in common with Lemon Studio and ML Studio before 28.1 (`own_profile`).
#[cfg(any(windows, unix))]
const SHARED: &str = "Lemon Studio";

/// The active profile, with the launcher's explicit choice taking precedence.
pub fn user_dir() -> Option<PathBuf> {
    if let Some(dir) = var("OPENSTUDIO_USER_DIR") {
        return Some(dir);
    }
    let root = platform_dir()?;
    if is_development_build() { return Some(root.join(PREVIEW_NAME)); }
    #[cfg(any(windows, unix))]
    return Some(own_profile::folder(&root));
    #[cfg(not(any(windows, unix)))]
    Some(root.join(APP_NAME))
}

/// Run before the desktop app reads its settings: AQUILA takes its own out of the folder it shared (`own_profile`).
pub fn adopt_profile() -> std::io::Result<()> {
    #[cfg(any(windows, unix))]
    if var("OPENSTUDIO_USER_DIR").is_none() && !is_development_build()
        && let Some(root) = platform_dir()
    {
        own_profile::adopt(&root)?;
    }
    Ok(())
}

pub fn is_preview_profile(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|name| name == PREVIEW_NAME)
}

/// Identifies personal builds even when their launcher supplies a different profile.
pub fn is_development_build() -> bool {
    development_exe(std::env::current_exe().ok().as_deref())
}

pub fn development_exe(exe: Option<&std::path::Path>) -> bool {
    exe.and_then(std::path::Path::file_stem).and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case(DEVELOPMENT_EXE)
                || name.eq_ignore_ascii_case("lemonstudio-development")
        })
}

/// A file or folder inside [`user_dir`].
pub fn user_file(name: &str) -> Option<PathBuf> {
    user_dir().map(|d| d.join(name))
}

/// Drive roots that can currently be browsed on Windows.
#[cfg(windows)]
pub fn windows_drive_roots() -> impl Iterator<Item = PathBuf> {
    (b'A'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", char::from(letter))))
        .filter(|path| path.is_dir())
}

/// A set, absolute environment variable (empty and relative values are ignored, as XDG asks).
fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

#[cfg(windows)]
fn platform_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::{SHGetKnownFolderPath, FOLDERID_RoamingAppData}};
    // Ask Windows for this user's actual folder, independently of the launcher's environment.
    let mut path = std::ptr::null_mut();
    // SAFETY: Windows allocates the terminated UTF-16 result; it is copied before being freed.
    let resolved = unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, std::ptr::null_mut(), &mut path);
        if result < 0 || path.is_null() {
            None
        } else {
            let mut len = 0;
            while *path.add(len) != 0 { len += 1; }
            let folder = PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, len)));
            CoTaskMemFree(path.cast());
            Some(folder)
        }
    };
    resolved.or_else(|| var("APPDATA"))
}

#[cfg(target_os = "macos")]
fn platform_dir() -> Option<PathBuf> {
    var("HOME").map(|h| h.join("Library").join("Application Support"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_dir() -> Option<PathBuf> {
    var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
}

#[cfg(not(any(windows, unix)))]
fn platform_dir() -> Option<PathBuf> {
    None
}

/// Default FL Studio install folder (data path): `OPENSTUDIO_FACTORY` if set, else the usual path.
pub fn default_fl_dir() -> PathBuf {
    std::env::var_os("OPENSTUDIO_FACTORY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Image-Line\FL Studio 2026"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn development_profile_is_isolated_for_direct_launch() {
        assert!(development_exe(Some(Path::new("ML Studio Development"))));
        assert!(development_exe(Some(Path::new("ml studio development.exe"))));
        assert!(!development_exe(Some(Path::new("ML Studio.exe"))));
        assert!(development_exe(Some(Path::new("lemonstudio-development.exe"))));
        assert!(development_exe(Some(Path::new("LEMONSTUDIO-DEVELOPMENT.exe"))));
        assert!(!development_exe(Some(Path::new("lemonstudio.exe"))));
        assert!(!development_exe(None));
    }
}
