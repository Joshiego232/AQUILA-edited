// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Release: application side of the release preparation workspace. Analysis, loudness/peak measurement,
//! streaming preview estimates, metadata/lyrics/artwork inspection and release package generation live in
//! `os-release`; this module connects them to the project and writes files on request.

use std::path::{Path, PathBuf};

use crate::app::{Action, App, State};

#[derive(Debug, Clone, PartialEq)]
pub enum RelAct {
    Open,
    Close,
    Tab(usize),
    ReadProject,
    Analyze,
    Profile(usize),
    Normalize(bool),
    Mono,
    Small,
    ToggleDeliverable(usize),
    AddTrackByRole,
    BuildPackage,
    ExportMetadata(u8),
    ExportLyrics(u8),
    ValidateLyrics,
    FindArtwork,
    LoadArtwork(String),
    OpenProjectInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelTab {
    Overview,
    Analysis,
    Preview,
    Deliverables,
    Metadata,
    Lyrics,
    Artwork,
    Package,
}

pub const TABS: [(&str, RelTab); 8] = [
    ("Overview", RelTab::Overview),
    ("Audio analysis", RelTab::Analysis),
    ("Streaming preview", RelTab::Preview),
    ("Deliverables", RelTab::Deliverables),
    ("Metadata", RelTab::Metadata),
    ("Lyrics", RelTab::Lyrics),
    ("Artwork", RelTab::Artwork),
    ("Export package", RelTab::Package),
];

pub struct ReleaseUi {
    pub open: bool,
    pub tab: usize,
    pub metadata: os_release::Metadata,
    pub analysis: Option<os_release::Analysis>,
    pub analysis_source: String,
    pub preview: os_release::preview::PreviewSettings,
    pub selected: Vec<String>,
    pub lyrics: os_release::LyricsDoc,
    pub lyrics_loaded: bool,
    pub artwork: Option<os_release::ArtworkInfo>,
    pub artwork_path: Option<String>,
    pub artwork_bytes: Vec<u8>,
    pub package_dir: Option<String>,
    pub qc: Vec<String>,
    pub lyrics_format: os_release::LyricFormat,
}

impl Default for ReleaseUi {
    fn default() -> Self {
        ReleaseUi {
            open: false,
            tab: 0,
            metadata: os_release::Metadata::default(),
            analysis: None,
            analysis_source: String::new(),
            preview: os_release::preview::PreviewSettings::default(),
            selected: vec!["distribution_master".into(), "instrumental".into(), "acapella".into(), "stems".into(), "artwork".into(), "lyrics".into(), "metadata".into()],
            lyrics: os_release::LyricsDoc::default(),
            lyrics_loaded: false,
            artwork: None,
            artwork_path: None,
            artwork_bytes: Vec::new(),
            package_dir: None,
            qc: Vec::new(),
            lyrics_format: os_release::LyricFormat::Lrc,
        }
    }
}

pub fn open(app: &mut App) {
    app.state.release.open = !app.state.release.open;
    if app.state.release.open {
        read_project(app);
        load_lyrics(app);
    }
    app.invalidate();
}

fn read_project(app: &mut App) {
    let title = app.state.project.info.title.clone();
    let author = app.state.project.info.author.clone();
    let genre = app.state.project.info.genre.clone();
    let tempo = app.state.tempo;
    let r = &mut app.state.release;
    if let Some(t) = title {
        r.metadata.title = t;
    }
    if let Some(a) = author {
        r.metadata.artist = a;
    }
    if let Some(g) = genre {
        r.metadata.genre = g;
    }
    if r.metadata.bpm.is_empty() {
        r.metadata.bpm = format!("{tempo:.1}");
    }
    if r.metadata.release_date.is_empty() {
        r.metadata.release_date = "2026-12-27".into();
    }
}

fn tps(s: &State) -> f64 {
    crate::score_log_ui::ticks_per_second(s).max(1.0)
}

fn load_lyrics(app: &mut App) {
    let s = &app.state;
    let lines = s
        .project
        .arrangement()
        .map(|arr| {
            let t = tps(s);
            arr.timeline
                .lyrics
                .iter()
                .filter(|l| !l.text.trim().is_empty())
                .map(|l| os_release::LyricLine { text: l.text.clone(), start: l.start.map(|x| f64::from(x) / t), end: l.end.map(|x| f64::from(x) / t), ..Default::default() })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let title = app.state.release.metadata.title.clone();
    app.state.release.lyrics = os_release::LyricsDoc { title: Some(title).filter(|t| !t.is_empty()), lines, ..Default::default() };
    app.state.release.lyrics_loaded = true;
}

/// Candidate rendered/recorded audio files in the project, in track order.
fn project_audio(s: &State) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for c in &s.project.channels {
        if let Some(p) = &c.sample_path {
            let path = PathBuf::from(p);
            if path.is_file() && !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

fn base_dir(s: &State) -> PathBuf {
    let dir = crate::data_folder::folder(s).unwrap_or_else(|| crate::track_rec::folder(s)).join("Releases");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn analyze(app: &mut App) {
    let files = project_audio(&app.state);
    let Some(path) = files.into_iter().max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)) else {
        app.state.message = Some("Release analysis: render or record a master WAV first (no audio file in the project)".into());
        app.invalidate();
        return;
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => { app.state.message = Some(format!("Could not read {}: {e}", path.display())); app.invalidate(); return; }
    };
    match os_release::analysis::read_wav(&bytes) {
        Ok(audio) => {
            let a = os_release::analyze(&audio);
            app.state.release.analysis_source = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            app.state.message = Some(format!("Analysed {} ({:.1} s): {:.1} LUFS, {:.1} dBTP", app.state.release.analysis_source, a.duration_secs, a.integrated_lufs, a.true_peak_db));
            app.state.release.analysis = Some(a);
        }
        Err(e) => app.state.message = Some(format!("Analysis failed for {}: {e}", path.display())),
    }
    app.invalidate();
}

fn find_artwork(app: &mut App) {
    let dir = crate::data_folder::folder(&app.state).unwrap_or_else(|| crate::track_rec::folder(&app.state));
    let mut found: Option<PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
            if name.contains("cover") || name.contains("artwork") || name.contains("folder") || name.ends_with(".png") || name.ends_with(".jpg") || name.ends_with(".jpeg") {
                if p.is_file() {
                    found = Some(p);
                    break;
                }
            }
        }
    }
    if let Some(p) = found {
        load_artwork(app, &p);
    } else {
        app.state.message = Some(format!("No artwork found in {}. Put cover.png or cover.jpg there (only the project's data folder is scanned).", dir.display()));
        app.invalidate();
    }
}

fn load_artwork(app: &mut App, path: &Path) {
    match std::fs::read(path) {
        Ok(bytes) => match os_release::inspect_artwork(&bytes) {
            Ok(info) => {
                app.state.release.artwork = Some(info.clone());
                app.state.release.artwork_path = Some(path.display().to_string());
                app.state.release.artwork_bytes = bytes;
                app.state.message = Some(format!("Artwork {}×{} ({}){}", info.width, info.height, info.color_space, if info.is_square() { "" } else { " — not square; crop before release" }));
            }
            Err(e) => app.state.message = Some(format!("{}: {e}", path.display())),
        },
        Err(e) => app.state.message = Some(format!("Could not read {}: {e}", path.display())),
    }
    app.invalidate();
}

fn build_package(app: &mut App) {
    let s = &app.state;
    let artist = if s.release.metadata.artist.trim().is_empty() { "Unknown Artist".to_string() } else { s.release.metadata.artist.clone() };
    let title = if s.release.metadata.title.trim().is_empty() { "Untitled".to_string() } else { s.release.metadata.title.clone() };
    let mut pkg = os_release::ReleasePackage::new(&artist, &title);
    // Real audio already rendered/recorded in the project goes into the package unchanged.
    let files = project_audio(s);
    for (i, path) in files.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("track-{}.wav", i + 1));
            let folder = if i == 0 { "Masters" } else { "Stems" };
            pkg.add(folder, &name, bytes);
        }
    }
    for l in &s.release.qc {
        pkg.report_lines.push(l.clone());
    }
    // Missing deliverable roles are listed for the QC report, not faked.
    if files.is_empty() {
        pkg.report_lines.push("Missing media: no rendered or recorded audio files were found in the project; export masters/stems before packaging".into());
    }
    let audio_lines: Vec<String> = s.release.analysis.as_ref().map(|a| vec![
        format!("Source: {}", s.release.analysis_source),
        format!("Integrated loudness: {:.2} LUFS", a.integrated_lufs),
        format!("Short-term loudness max: {:.2} LUFS, min: {:.2} LUFS", a.short_term_max_lufs, a.short_term_min_lufs),
        format!("Momentary loudness max: {:.2} LUFS", a.momentary_max_lufs),
        format!("Loudness range: {:.2} LU", a.loudness_range_lu),
        format!("True peak: {:.2} dBTP, sample peak: {:.2} dBFS", a.true_peak_db, a.sample_peak_db),
        format!("RMS: {:.2} dBFS, crest: {:.2} dB", a.rms_db, a.crest_db),
        format!("Stereo correlation: {:.2}, balance: {:.2}, mono loss: {:.2} dB", a.stereo_correlation, a.stereo_balance, a.mono_loss_db),
        format!("Sample rate: {} Hz, bit depth: {}-bit", a.sample_rate, a.bit_depth),
        format!("Warnings: {}", if a.warnings.is_empty() { "none".to_string() } else { a.warnings.iter().map(|w| w.text.clone()).collect::<Vec<_>>().join("; ") }),
    ]).unwrap_or_default();
    pkg.add_text("Lyrics", "lyrics.lrc", &s.release.lyrics.export(os_release::LyricFormat::Lrc));
    pkg.add_text("Lyrics", "lyrics.ttml", &s.release.lyrics.export(os_release::LyricFormat::Ttml));
    pkg.add_text("Lyrics", "lyrics.txt", &s.release.lyrics.export(os_release::LyricFormat::Txt));
    pkg.add_text("Metadata", "metadata.json", &s.release.metadata.to_json());
    pkg.add_text("Metadata", "metadata.csv", &s.release.metadata.to_csv());
    pkg.add_text("Metadata", "metadata.txt", &s.release.metadata.to_text());
    if !s.release.artwork_bytes.is_empty() {
        let name = s.release.artwork_path.as_ref().and_then(|p| Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| "cover.png".into());
        pkg.add("Artwork", &name, s.release.artwork_bytes.clone());
    }
    // QC: required albums sections + metadata validation + analysis warnings.
    let mut qc = pkg.qc(&["Masters", "Lyrics", "Metadata", "Reports", "Checksums"]);
    if files.is_empty() {
        qc.push("Missing media: no rendered or recorded audio files were found in the project; export masters/stems before packaging".into());
    }
    for m in s.release.metadata.validate() {
        qc.push(format!("Metadata: {m}"));
    }
    for m in s.release.lyrics.validate() {
        qc.push(format!("Lyrics: {m}"));
    }
    if let Some(a) = &s.release.analysis {
        for w in &a.warnings {
            let at = w.at_secs.map(|t| format!(" at {t:.2} s")).unwrap_or_default();
            qc.push(format!("Audio warning{at}: {}", w.text));
        }
    }
    if let Some(art) = &s.release.artwork {
        for w in art.warnings() {
            qc.push(format!("Artwork: {w}"));
        }
    } else {
        qc.push("Artwork: no artwork loaded".into());
    }
    for l in &qc {
        pkg.report_lines.push(l.clone());
    }
    let dir = base_dir(s);
    let old = app.state.release.package_dir.clone();
    match pkg.write(&dir, &audio_lines) {
        Ok(root) => {
            let zip_path = root.with_extension("zip");
            let _ = std::fs::write(&zip_path, pkg.zip_bytes());
            app.state.release.package_dir = Some(root.display().to_string());
            app.state.release.qc = qc;
            let n = pkg.files.len();
            app.state.message = Some(format!("Release package written: {} ({} files, QC notes: {}, zip: {})", root.display(), n, app.state.release.qc.len(), zip_path.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()));
        }
        Err(e) => {
            app.state.release.package_dir = old;
            app.state.message = Some(format!("Could not write release package: {e}"));
        }
    }
    app.invalidate();
}

fn export_metadata(app: &mut App, kind: u8) {
    let dir = base_dir(&app.state);
    let m = app.state.release.metadata.clone();
    let (name, text) = match kind { 0 => ("metadata.json", m.to_json()), 1 => ("metadata.csv", m.to_csv()), _ => ("metadata.txt", m.to_text()) };
    let path = dir.join(name);
    match std::fs::write(&path, text) {
        Ok(()) => app.state.message = Some(format!("Wrote {}", path.display())),
        Err(e) => app.state.message = Some(format!("Could not write {}: {e}", path.display())),
    }
    app.invalidate();
}

fn export_lyrics(app: &mut App, kind: u8) {
    let dir = base_dir(&app.state);
    let d = app.state.release.lyrics.clone();
    let formats = [
        (os_release::LyricFormat::Txt, "lyrics.txt"),
        (os_release::LyricFormat::Lrc, "lyrics.lrc"),
        (os_release::LyricFormat::EnhancedLrc, "lyrics.enhanced.lrc"),
        (os_release::LyricFormat::Srt, "lyrics.srt"),
        (os_release::LyricFormat::Vtt, "lyrics.vtt"),
        (os_release::LyricFormat::Ttml, "lyrics.ttml"),
    ];
    let (fmt, name) = formats[(kind as usize).min(formats.len() - 1)];
    let path = dir.join(name);
    match std::fs::write(&path, d.export(fmt)) {
        Ok(()) => app.state.message = Some(format!("Wrote {}", path.display())),
        Err(e) => app.state.message = Some(format!("Could not write {}: {e}", path.display())),
    }
    app.invalidate();
}

pub fn act(app: &mut App, a: RelAct) {
    match a {
        RelAct::Open => open(app),
        RelAct::Close => {
            app.state.release.open = false;
            app.invalidate();
        }
        RelAct::Tab(i) => {
            app.state.release.tab = i.min(TABS.len() - 1);
            app.invalidate();
        }
        RelAct::ReadProject => {
            read_project(app);
            app.state.message = Some("Release metadata read from the project (edit title/artist/genre in Project info, F11)".into());
            app.invalidate();
        }
        RelAct::Analyze => analyze(app),
        RelAct::Profile(i) => {
            let p = os_release::preview::PROFILES.get(i).cloned().unwrap_or_else(|| os_release::preview::PROFILES[0].clone());
            app.state.release.preview.target_lufs = p.target_lufs;
            app.state.release.preview.ceiling_dbtp = p.ceiling_dbtp;
            app.state.message = Some(format!("{}: {}", p.name, p.note));
            app.invalidate();
        }
        RelAct::Normalize(on) => {
            app.state.release.preview.normalized = on;
            app.state.message = Some(if on { "Streaming preview: normalized monitoring (estimated, non-destructive)".into() } else { "Streaming preview: original".into() });
            app.invalidate();
        }
        RelAct::Mono => {
            app.state.release.preview.mono = !app.state.release.preview.mono;
            app.invalidate();
        }
        RelAct::Small => {
            app.state.release.preview.small_speaker = !app.state.release.preview.small_speaker;
            app.invalidate();
        }
        RelAct::ToggleDeliverable(i) => {
            if let Some(d) = os_release::deliverables::DELIVERABLES.get(i) {
                let id = d.id.to_string();
                if let Some(pos) = app.state.release.selected.iter().position(|x| *x == id) {
                    app.state.release.selected.remove(pos);
                } else {
                    app.state.release.selected.push(id);
                }
            }
            app.invalidate();
        }
        RelAct::AddTrackByRole => {
            app.state.message = Some("Track and bus roles are listed in the Deliverables tab; assign stems per track in the Mixer".into());
            app.invalidate();
        }
        RelAct::BuildPackage => build_package(app),
        RelAct::ExportMetadata(kind) => export_metadata(app, kind),
        RelAct::ExportLyrics(kind) => export_lyrics(app, kind),
        RelAct::ValidateLyrics => {
            let v = app.state.release.lyrics.validate();
            app.state.message = Some(if v.is_empty() { "Lyrics: no timing problems found".into() } else { format!("Lyrics: {}", v.join("; ")) });
            app.invalidate();
        }
        RelAct::FindArtwork => find_artwork(app),
        RelAct::LoadArtwork(path) => {
            let p = PathBuf::from(path);
            load_artwork(app, &p);
        }
        RelAct::OpenProjectInfo => {
            app.state.release.open = false;
            app.act(Action::Settings(crate::views::settings::SAct::Number("release")));
            app.invalidate();
        }
    }
}

/// Estimated preview gain for the analysed audio under the current preview settings.
pub fn estimate(s: &State) -> Option<os_release::preview::PreviewEstimate> {
    let a = s.release.analysis.as_ref()?;
    Some(os_release::preview::estimate(a.integrated_lufs, a.true_peak_db, s.release.preview.target_lufs, s.release.preview.ceiling_dbtp))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let mut app = App::new(None);
        app.plugins.effects = crate::plugins::builtin_effects();
        let _ = crate::settings_file::write("release_test", "");
        app
    }

    fn write_test_wav(path: &Path, rate: u32, secs: f32) {
        let n = (rate as f32 * secs) as usize;
        let data_len = n * 2 * 4;
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&3u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 8).to_le_bytes());
        w.extend_from_slice(&8u16.to_le_bytes());
        w.extend_from_slice(&32u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data_len as u32).to_le_bytes());
        for i in 0..n {
            let s = 0.2 * (2.0 * std::f32::consts::PI * 997.0 * i as f32 / rate as f32).sin();
            w.extend_from_slice(&s.to_le_bytes());
            w.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, w).unwrap();
    }

    #[test]
    fn release_panel_opens_syncs_metadata_and_has_eight_tabs() {
        let mut app = test_app();
        app.state.project.info.title = Some("My Song".into());
        app.state.project.info.author = Some("My Artist".into());
        open(&mut app);
        assert!(app.state.release.open);
        assert_eq!(app.state.release.metadata.title, "My Song");
        assert_eq!(app.state.release.metadata.artist, "My Artist");
        assert_eq!(TABS.len(), 8);
        assert!(app.state.release.metadata.validate().is_empty());
        for i in 0..TABS.len() {
            act(&mut app, RelAct::Tab(i));
            assert_eq!(app.state.release.tab, i);
        }
        act(&mut app, RelAct::Close);
        assert!(!app.state.release.open);
    }

    #[test]
    fn analysis_reads_project_wav_and_preview_estimate_is_computed() {
        let mut app = test_app();
        let dir = std::env::temp_dir().join(format!("aquila-release-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("master.wav");
        write_test_wav(&wav, 48_000, 2.0);
        app.state.project.channels[0].sample_path = Some(wav.display().to_string());
        act(&mut app, RelAct::Analyze);
        let a = app.state.release.analysis.clone().expect("analysis ran");
        assert!((a.sample_rate - 48_000) as i64 == 0);
        assert_eq!(a.bit_depth, 32);
        assert!(a.integrated_lufs.is_finite() && a.integrated_lufs < -10.0);
        assert!(a.integrated_lufs > -30.0);
        assert!(a.true_peak_db.is_finite());
        let est = estimate(&app.state).unwrap();
        assert!(est.note.contains("gain"));
        act(&mut app, RelAct::Profile(5));
        assert_eq!(app.state.release.preview.target_lufs, -23.0);
        act(&mut app, RelAct::Mono);
        assert!(app.state.release.preview.mono);
        let _ = std::fs::remove_file(&wav);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn package_and_metadata_and_lyrics_exports_write_real_files() {
        let mut app = test_app();
        app.state.project.info.title = Some("Song".into());
        app.state.project.info.author = Some("Artist".into());
        open(&mut app);
        let release = app.state.release.metadata.release_date.clone();
        act(&mut app, RelAct::BuildPackage);
        let root = app.state.release.package_dir.clone().expect("package written");
        let root = PathBuf::from(&root);
        assert!(root.join("Masters").is_dir());
        assert!(root.join("Metadata").join("metadata.json").exists());
        assert!(root.join("Lyrics").join("lyrics.lrc").exists());
        assert!(root.join("Reports").join("quality-control.txt").exists());
        assert!(root.join("Checksums").join("SHA256SUMS.txt").exists());
        assert!(root.with_extension("zip").exists());
        assert!(app.state.release.qc.iter().any(|q| q.contains("Missing media")), "missing audio is reported");
        assert!(release == "2026-12-27" || !release.is_empty());
        for kind in 0..3 {
            act(&mut app, RelAct::ExportMetadata(kind));
        }
        for kind in 0..6 {
            act(&mut app, RelAct::ExportLyrics(kind));
        }
        let dir = base_dir(&app.state);
        assert!(dir.join("metadata.csv").exists());
        assert!(dir.join("lyrics.ttml").exists());
        act(&mut app, RelAct::ValidateLyrics);
        // Clean up the package this test wrote.
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_file(root.with_extension("zip"));
    }
}
