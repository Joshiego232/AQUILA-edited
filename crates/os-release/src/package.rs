// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Release package: folder layout, SHA-256 checksums, quality-control report, safe existing-file handling and a
//! minimal ZIP writer (stored entries, standard CRC-32 and local/central headers).

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct PackageFile {
    /// Folder inside the release package, e.g. "Masters".
    pub folder: &'static str,
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct ReleasePackage {
    pub artist: String,
    pub title: String,
    pub files: Vec<PackageFile>,
    pub report_lines: Vec<String>,
}

pub const FOLDERS: &[&str] = &["Masters", "Instrumental", "Acapella", "Performance", "Stems", "Artwork", "Lyrics", "Metadata", "Reports", "Checksums"];

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn safe_component(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| match c { '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_', c if c.is_control() => '_', c => c }).collect();
    let t = cleaned.trim().trim_matches('.').to_owned();
    if t.is_empty() { "Untitled".into() } else { t.chars().take(140).collect() }
}

impl ReleasePackage {
    pub fn new(artist: &str, title: &str) -> Self {
        ReleasePackage { artist: artist.trim().to_owned(), title: title.trim().to_owned(), ..Default::default() }
    }

    /// The package root folder name: `Artist - Title`.
    pub fn root_name(&self) -> String {
        let a = if self.artist.is_empty() { "Unknown Artist" } else { &self.artist };
        let t = if self.title.is_empty() { "Untitled" } else { &self.title };
        safe_component(&format!("{a} - {t}"))
    }

    pub fn add(&mut self, folder: &'static str, name: &str, bytes: Vec<u8>) {
        if !FOLDERS.contains(&folder) {
            self.report_lines.push(format!("Warning: unknown package folder \"{folder}\""));
            return;
        }
        let name = safe_component(name);
        // Safe handling of existing files: a duplicate name inside one package folder gets a numbered suffix.
        let mut unique = name.clone();
        let mut n = 2;
        while self.files.iter().any(|f| f.folder == folder && f.name == unique) {
            unique = format!("{n}-{name}");
            n += 1;
        }
        self.files.push(PackageFile { folder, name: unique, bytes });
    }

    pub fn add_text(&mut self, folder: &'static str, name: &str, text: &str) {
        self.add(folder, name, text.as_bytes().to_vec());
    }

    /// SHA-256 lines for every exported file (plus metadata, reports and checksums themselves).
    pub fn checksums(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .files
            .iter()
            .map(|f| (format!("{}/{}", f.folder, f.name), sha256_hex(&f.bytes)))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Checks that required sections and files are present; returns problems as text. Missing media is listed, not faked.
    pub fn qc(&self, required_folders: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for folder in required_folders {
            if !self.files.iter().any(|f| f.folder == *folder) {
                out.push(format!("Missing section: {folder}/ has no files"));
            }
        }
        if self.artist.is_empty() || self.title.is_empty() {
            out.push("Artist or title is empty; the package name uses a placeholder".into());
        }
        let mut seen = std::collections::HashSet::new();
        for f in &self.files {
            if !seen.insert((f.folder, f.name.clone())) {
                out.push(format!("Duplicate file {}/{}", f.folder, f.name));
            }
            if f.bytes.is_empty() {
                out.push(format!("Empty file {}/{}", f.folder, f.name));
            }
        }
        out
    }

    /// Human-readable quality-control report with measurements, warnings and checksums.
    pub fn report(&self, audio_lines: &[String]) -> String {
        let mut out = String::new();
        out.push_str(&format!("AQUILA Release — Quality control report\nArtist: {}\nTitle: {}\n\n", if self.artist.is_empty() { "(not set)" } else { &self.artist }, if self.title.is_empty() { "(not set)" } else { &self.title }));
        out.push_str("Audio analysis\n");
        if audio_lines.is_empty() {
            out.push_str("  (no audio was analysed for this package)\n");
        } else {
            for l in audio_lines {
                out.push_str(&format!("  {l}\n"));
            }
        }
        out.push_str("\nPackage contents\n");
        for f in &self.files {
            out.push_str(&format!("  {}/{} ({} bytes)\n", f.folder, f.name, f.bytes.len()));
        }
        let sums = self.checksums();
        if !sums.is_empty() {
            out.push_str("\nSHA-256\n");
            for (path, sum) in sums {
                out.push_str(&format!("  {sum}  {path}\n"));
            }
        }
        if !self.report_lines.is_empty() {
            out.push_str("\nNotes\n");
            for l in &self.report_lines {
                out.push_str(&format!("  {l}\n"));
            }
        }
        out.push_str("\nChecksums are SHA-256 of the exact exported bytes. Measurements follow ITU-R BS.1770 / EBU R128 principles and are estimates, not certified compliance. No guarantee of acceptance by any distributor or platform is made.\n");
        out
    }

    /// Writes the package folders and a matching stored ZIP into `parent`, never overwriting an existing folder or
    /// ZIP archive (even when the title contains dots). Returns `(root_dir, zip_path)`.
    pub fn write_with_zip(&self, parent: &Path, audio_lines: &[String]) -> Result<(PathBuf, PathBuf), String> {
        use std::io::Write;
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        let base = self.root_name();
        let mut name = base.clone();
        let mut root = parent.join(&name);
        let mut zip_path = parent.join(format!("{name}.zip"));
        let mut n = 2;
        while root.exists() || zip_path.exists() {
            name = format!("{base} ({n})");
            root = parent.join(&name);
            zip_path = parent.join(format!("{name}.zip"));
            n += 1;
        }
        let (report, sums_text) = self.write_into(&root, audio_lines)?;
        let zip_bytes = self.build_zip(&name, &report, &sums_text);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&zip_path)
            .map_err(|e| format!("{}: {e}", zip_path.display()))?;
        f.write_all(&zip_bytes).map_err(|e| format!("{}: {e}", zip_path.display()))?;
        f.flush().map_err(|e| format!("{}: {e}", zip_path.display()))?;
        Ok((root, zip_path))
    }

    fn write_into(&self, root: &Path, audio_lines: &[String]) -> Result<(String, String), String> {
        for folder in FOLDERS {
            std::fs::create_dir_all(root.join(folder)).map_err(|e| format!("{}: {e}", root.join(folder).display()))?;
        }
        for f in &self.files {
            let path = root.join(f.folder).join(&f.name);
            std::fs::write(&path, &f.bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let mut sums = self.checksums();
        let report = self.report(audio_lines);
        sums.push(("Reports/quality-control.txt".into(), sha256_hex(report.as_bytes())));
        sums.sort_by(|a, b| a.0.cmp(&b.0));
        let mut sums_text = String::new();
        for (path, sum) in &sums {
            sums_text.push_str(&format!("{sum}  {path}\n"));
        }
        std::fs::write(root.join("Reports").join("quality-control.txt"), &report).map_err(|e| e.to_string())?;
        std::fs::write(root.join("Checksums").join("SHA256SUMS.txt"), &sums_text).map_err(|e| e.to_string())?;
        Ok((report, sums_text))
    }

    fn build_zip(&self, root_name: &str, report: &str, sums_text: &str) -> Vec<u8> {
        let mut entries: Vec<(String, Vec<u8>)> = self.files.iter().map(|f| (format!("{root_name}/{}/{}", f.folder, f.name), f.bytes.clone())).collect();
        entries.push((format!("{root_name}/Reports/quality-control.txt"), report.as_bytes().to_vec()));
        entries.push((format!("{root_name}/Checksums/SHA256SUMS.txt"), sums_text.as_bytes().to_vec()));
        zip_stored(&entries)
    }

    /// Writes the package folders into `parent/Artist - Title/`, never overwriting an existing package folder: if it
    /// exists, a numbered name is chosen instead. Returns the package root.
    pub fn write(&self, parent: &Path, audio_lines: &[String]) -> Result<PathBuf, String> {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        let base = self.root_name();
        let mut root = parent.join(&base);
        let mut n = 2;
        while root.exists() {
            root = parent.join(format!("{base} ({n})"));
            n += 1;
        }
        self.write_into(&root, audio_lines)?;
        Ok(root)
    }

    /// The same package as a stored ZIP archive (no compression, standard ZIP headers so any unzip tool opens it).
    pub fn zip_bytes(&self) -> Vec<u8> {
        let mut sums = self.checksums();
        let report = self.report(&[]);
        sums.push(("Reports/quality-control.txt".into(), sha256_hex(report.as_bytes())));
        sums.sort_by(|a, b| a.0.cmp(&b.0));
        let mut sums_text = String::new();
        for (path, sum) in &sums {
            sums_text.push_str(&format!("{sum}  {path}\n"));
        }
        self.build_zip(&self.root_name(), &report, &sums_text)
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Minimal ZIP writer with stored (method 0) entries. Uses UTF-8 names and standard local/central/end records.
pub fn zip_stored(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut offset = 0u32;
    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date (dos epoch ok)
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
        offset = offset.wrapping_add((30 + name_bytes.len() + data.len()) as u32);
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_known_sha256_values() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn package_writes_folders_checksums_report_and_zip_without_overwriting() {
        let mut p = ReleasePackage::new("Artist", "Title");
        p.add("Masters", "master.wav", b"RIFFDATA".to_vec());
        p.add("Masters", "master.wav", b"OTHER".to_vec());
        p.add("Lyrics", "lyrics.lrc", b"[00:01.00]Hi".to_vec());
        assert_eq!(p.files.len(), 3);
        assert_eq!(p.files[1].name, "2-master.wav", "duplicate name gets a suffix");
        let sums = p.checksums();
        assert_eq!(sums.len(), 3);
        assert!(sums.iter().any(|(path, sum)| path == "Masters/master.wav" && sum == &sha256_hex(b"RIFFDATA")));
        let qc = p.qc(&["Masters", "Artwork", "Metadata"]);
        assert!(qc.iter().any(|s| s.contains("Artwork")));
        assert!(qc.iter().any(|s| s.contains("Metadata")));
        assert!(!qc.iter().any(|s| s.contains("Masters")));
        let dir = std::env::temp_dir().join(format!("os-release-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = p.write(&dir, &["Integrated loudness: -14.0 LUFS".into()]).unwrap();
        assert!(root.join("Masters").join("master.wav").exists());
        assert!(root.join("Reports").join("quality-control.txt").exists());
        assert!(root.join("Checksums").join("SHA256SUMS.txt").exists());
        for folder in FOLDERS {
            assert!(root.join(folder).is_dir(), "folder {folder}");
        }
        // Second write must not overwrite the first package.
        let root2 = p.write(&dir, &[]).unwrap();
        assert_ne!(root, root2);
        assert!(root2.ends_with("Artist - Title (2)"));
        let zip = p.zip_bytes();
        assert_eq!(&zip[0..4], b"PK\x03\x04");
        assert!(zip.windows(4).any(|w| w == b"PK\x01\x02"));
        assert!(zip.windows(4).any(|w| w == b"PK\x05\x06"));
        let text = String::from_utf8_lossy(&zip);
        assert!(text.contains("Masters/master.wav"));
        assert!(text.contains("quality-control.txt"));
        // write_with_zip keeps pre-existing zips, preserves dots in titles, and embeds the exact QC report & hashes.
        let mut dotted = ReleasePackage::new("Artist", "Song v1.0");
        dotted.add("Masters", "master.wav", b"DATA".to_vec());
        std::fs::create_dir_all(&dir).unwrap();
        let existing_zip = dir.join("Artist - Song v1.0.zip");
        std::fs::write(&existing_zip, b"keep-existing-zip").unwrap();
        let (r_zip, z_path) = dotted.write_with_zip(&dir, &["Integrated loudness: -12.3 LUFS".into()]).unwrap();
        assert_eq!(std::fs::read(&existing_zip).unwrap(), b"keep-existing-zip");
        assert!(r_zip.ends_with("Artist - Song v1.0 (2)"), "{}", r_zip.display());
        assert!(z_path.ends_with("Artist - Song v1.0 (2).zip"), "{}", z_path.display());
        let z_text = String::from_utf8_lossy(&std::fs::read(&z_path).unwrap()).into_owned();
        assert!(z_text.contains("Artist - Song v1.0 (2)/Masters/master.wav"));
        assert!(z_text.contains("Integrated loudness: -12.3 LUFS"));
        let folder_sums = std::fs::read_to_string(r_zip.join("Checksums").join("SHA256SUMS.txt")).unwrap();
        assert!(folder_sums.contains("Reports/quality-control.txt"));
        assert!(z_text.contains(&folder_sums));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
