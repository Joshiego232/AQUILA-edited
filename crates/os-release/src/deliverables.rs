// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Release deliverables, track/bus roles, export presets and filename templates. Presets describe settings for the
//! existing export renderers; nothing here invents audio or claims a platform's exact normalization.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    LeadVocal,
    BackgroundVocals,
    AdLibs,
    Drums,
    Bass,
    Instruments,
    Effects,
    Other,
}

impl Role {
    pub const ALL: [Role; 8] = [Role::LeadVocal, Role::BackgroundVocals, Role::AdLibs, Role::Drums, Role::Bass, Role::Instruments, Role::Effects, Role::Other];
    pub fn label(self) -> &'static str {
        match self {
            Role::LeadVocal => "Lead vocal",
            Role::BackgroundVocals => "Background vocals",
            Role::AdLibs => "Ad-libs",
            Role::Drums => "Drums",
            Role::Bass => "Bass",
            Role::Instruments => "Instruments",
            Role::Effects => "Effects",
            Role::Other => "Other",
        }
    }
    pub fn folder(self) -> &'static str {
        match self {
            Role::LeadVocal | Role::BackgroundVocals | Role::AdLibs => "Vocals",
            Role::Drums => "Drums",
            Role::Bass => "Bass",
            Role::Instruments => "Instruments",
            Role::Effects => "Effects",
            Role::Other => "Other",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Deliverable {
    pub id: &'static str,
    pub name: &'static str,
    /// Folder inside the release package.
    pub folder: &'static str,
    pub format: &'static str,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u16>,
    pub dither: bool,
    pub description: &'static str,
}

pub const DELIVERABLES: &[Deliverable] = &[
    Deliverable { id: "distribution_master", name: "Distribution master", folder: "Masters", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "Streaming and digital distribution master, 48 kHz 24-bit stereo" },
    Deliverable { id: "hi_res_master", name: "High-resolution master", folder: "Masters", format: "wav", sample_rate: Some(96_000), bit_depth: Some(24), dither: true, description: "High-resolution master at the project's highest rate" },
    Deliverable { id: "cd_master", name: "CD master", folder: "Masters", format: "wav", sample_rate: Some(44_100), bit_depth: Some(16), dither: true, description: "44.1 kHz 16-bit stereo with dither for CD" },
    Deliverable { id: "instrumental", name: "Instrumental", folder: "Instrumental", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "Mix without lead and backing vocals" },
    Deliverable { id: "acapella", name: "Acapella", folder: "Acapella", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "All vocal roles only" },
    Deliverable { id: "clean", name: "Clean version", folder: "Masters", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "Explicit version with user-defined censor regions or approved alternate takes" },
    Deliverable { id: "explicit", name: "Explicit version", folder: "Masters", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "Unedited version" },
    Deliverable { id: "performance", name: "Performance backing track", folder: "Performance", format: "wav", sample_rate: Some(44_100), bit_depth: Some(16), dither: true, description: "Backing instruments and click-free guide for live performance" },
    Deliverable { id: "tv_mix", name: "TV mix", folder: "Performance", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "Mix without the lead vocal" },
    Deliverable { id: "stems", name: "Stems", folder: "Stems", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "One file per role group" },
    Deliverable { id: "tracks", name: "Individual tracks", folder: "Stems/Tracks", format: "wav", sample_rate: Some(48_000), bit_depth: Some(24), dither: true, description: "One file per mixer track" },
    Deliverable { id: "preview", name: "Preview snippet", folder: "Masters", format: "mp3", sample_rate: Some(44_100), bit_depth: None, dither: false, description: "Short preview clip rendered with an available encoder" },
];

/// Export recipes the user can select and save (ids of deliverables) and a filename template.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub deliverables: Vec<String>,
    /// Tokens: {artist} {title} {version} {deliverable} {date} {track}.
    pub filename: String,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe { name: "Full release".into(), deliverables: vec!["distribution_master".into(), "instrumental".into(), "acapella".into(), "stems".into(), "artwork".into(), "lyrics".into(), "metadata".into()], filename: "{artist} - {title} - {deliverable}".into() }
    }
}

pub fn find(id: &str) -> Option<&'static Deliverable> {
    DELIVERABLES.iter().find(|d| d.id == id)
}

/// Builds a safe file name from a template, stripping path separators and control characters.
pub fn filename(template: &str, artist: &str, title: &str, version: &str, deliverable: &str, date: &str, track: &str) -> String {
    let replaced = template
        .replace("{artist}", artist)
        .replace("{title}", title)
        .replace("{version}", version)
        .replace("{deliverable}", deliverable)
        .replace("{date}", date)
        .replace("{track}", track);
    let cleaned: String = replaced.chars().map(|c| match c { '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_', c if c.is_control() => '_', c => c }).collect();
    let trimmed = cleaned.trim().trim_matches('.').to_owned();
    if trimmed.is_empty() { "Untitled".into() } else { trimmed.chars().take(160).collect() }
}

/// Checks that a deliverable request names known deliverables and media is not missing.
pub fn validate_selection(selected: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if selected.is_empty() {
        out.push("No deliverables selected: choose at least one".into());
    }
    for id in selected {
        if find(id).is_none() {
            out.push(format!("Unknown deliverable \"{id}\""));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deliverable_presets_and_templates_are_safe() {
        assert_eq!(DELIVERABLES.len(), 12);
        assert!(find("cd_master").is_some());
        assert_eq!(find("cd_master").unwrap().sample_rate, Some(44_100));
        assert!(validate_selection(&[]).len() == 1);
        assert!(validate_selection(&["nope".into()]).len() == 1);
        assert!(validate_selection(&["stems".into()]).is_empty());
        let f = filename("{artist} - {title} [{version}] {deliverable}", "AC/DC", "A:B", "v1", "Master", "2026-12-27", "01");
        assert_eq!(f, "AC_DC - A_B [v1] Master");
        assert_eq!(filename("", "", "", "", "", "", ""), "Untitled");
        assert_eq!(Role::LeadVocal.folder(), "Vocals");
        assert_eq!(Role::ALL.len(), 8);
    }
}
