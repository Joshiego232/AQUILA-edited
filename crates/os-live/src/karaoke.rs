// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Headless helpers for Karaoke own files, stem classification and setlists.
//! Contains no UI code so mobile or CLI front-ends can reuse it directly.

use std::path::{Path, PathBuf};

pub const AUDIO_EXTS: [&str; 7] = ["wav", "aif", "aiff", "flac", "mp3", "ogg", "m4a"];
pub const LYRIC_EXTS: [&str; 2] = ["lrc", "txt"];
pub const VOCAL_WORDS: [&str; 8] = ["vocals", "vocal", "voice", "vox", "voce", "voci", "lead", "acapella"];
pub const BACKING_WORDS: [&str; 4] = ["instrumental", "karaoke", "backing", "base"];

/// Finds a sibling `.lrc` file with the same stem name as `audio`.
pub fn sibling_lrc(audio: &Path) -> Option<PathBuf> {
    let exact = audio.with_extension("lrc");
    if exact.is_file() { return Some(exact); }
    let stem = audio.file_stem()?.to_str()?;
    let parent = audio.parent()?;
    std::fs::read_dir(parent).ok()?.filter_map(Result::ok).map(|e| e.path()).find(|p| {
        p.is_file()
            && ext_lower(p) == "lrc"
            && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(stem))
    })
}

/// Whether a single song filename clearly says it is already an instrumental/karaoke backing track.
pub fn is_backing_name(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { return false };
    let lower = stem.to_lowercase();
    let spaced: String = lower.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    // Ace of Base is a band.
    if tokens.iter().enumerate().any(|(at, w)| BACKING_WORDS.contains(w) && !(at > 0 && tokens[at - 1] == "of")) { return true; }
    tokens.windows(2).any(|pair| pair == ["minus", "one"])
}

/// Whether dropping this single audio file onto the karaoke stage should skip stem separation.
pub fn should_skip_separation(audio: &Path) -> bool {
    sibling_lrc(audio).is_some() || is_backing_name(audio)
}

/// Readiness badge of a song in the karaoke setlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongStatus {
    Ready,
    Preparing,
    Missing,
    NeedsPrepare,
}

/// Computes the status of `song` at `index` without modifying anything.
pub fn song_status(song: &crate::Song, index: usize, preparing: Option<usize>, exists: impl Fn(&str) -> bool) -> SongStatus {
    if preparing == Some(index) { return SongStatus::Preparing; }
    let mut has_audio = false;
    let mut missing = false;
    for p in song.project.iter().chain(song.backing_track.iter()).chain(song.stems.iter()) {
        has_audio = true;
        if !exists(p) { missing = true; }
    }
    if let Some(l) = &song.lyrics_file { if !exists(l) { missing = true; } }
    if !has_audio || missing { return SongStatus::Missing; }
    if song.project.is_some()
        || !song.stems.is_empty()
        || song.backing_track.as_deref().is_some_and(|b| should_skip_separation(Path::new(b)))
    {
        SongStatus::Ready
    } else {
        SongStatus::NeedsPrepare
    }
}

/// Builds a `Song` entry from a saved `.lmn` project, own files, or a folder (never accepts `.zip`).
pub fn song_from_paths(paths: &[PathBuf]) -> Option<crate::Song> {
    if paths.len() == 1 && is_project_path(&paths[0]) {
        let p = &paths[0];
        let title = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Song".into());
        return Some(crate::Song { title, project: Some(p.to_string_lossy().into_owned()), ..Default::default() });
    }
    match classify(paths) {
        OwnFiles::Backing { audio, lyrics } => {
            let title = audio.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Song".into());
            let lyrics = lyrics.or_else(|| sibling_lrc(&audio));
            Some(crate::Song {
                title,
                backing_track: Some(audio.to_string_lossy().into_owned()),
                lyrics_file: lyrics.map(|l| l.to_string_lossy().into_owned()),
                ..Default::default()
            })
        }
        OwnFiles::Stems { audio, lyrics } => {
            let title = if paths.len() == 1 && paths[0].is_dir() {
                paths[0].file_name().map(|s| s.to_string_lossy().into_owned())
            } else {
                audio[0].parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned())
            }.unwrap_or_else(|| "Stems".into());
            Some(crate::Song {
                title,
                stems: audio.into_iter().map(|p| p.to_string_lossy().into_owned()).collect(),
                lyrics_file: lyrics.map(|l| l.to_string_lossy().into_owned()),
                ..Default::default()
            })
        }
        OwnFiles::Empty => None,
    }
}

/// Whether `path`'s filename stem contains one of the vocal stem keywords as a word.
pub fn is_vocal_stem(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { return false };
    let lower = stem.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|w| VOCAL_WORDS.contains(&w))
}

/// Indices of stems in `paths` whose names look like a lead vocal track.
pub fn vocal_stem_indices(paths: &[PathBuf]) -> Vec<usize> {
    paths.iter().enumerate().filter(|(_, p)| is_vocal_stem(p)).map(|(i, _)| i).collect()
}

fn ext_lower(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn is_audio_path(path: &Path) -> bool {
    AUDIO_EXTS.contains(&ext_lower(path).as_str())
}

pub fn is_lyric_path(path: &Path) -> bool {
    LYRIC_EXTS.contains(&ext_lower(path).as_str())
}

/// Only `.lmn` project files belong in a setlist (opening a `.zip` unpacks a new folder every time).
pub fn is_project_path(path: &Path) -> bool {
    ext_lower(path) == "lmn"
}

/// What a selection or folder of the user's own karaoke files contains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnFiles {
    Backing { audio: PathBuf, lyrics: Option<PathBuf> },
    Stems { audio: Vec<PathBuf>, lyrics: Option<PathBuf> },
    Empty,
}

/// Expands folders one level deep, skipping hidden files and subdirectories.
pub fn expand_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        if path.is_dir() {
            if let Ok(read) = std::fs::read_dir(path) {
                let mut children: Vec<PathBuf> = read
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')))
                    .collect();
                children.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
                out.extend(children);
            }
        } else if path.is_file() || !path.exists() {
            out.push(path.clone());
        }
    }
    out
}

/// Classifies dropped or selected files/folders into a single backing track, multiple stems, or empty.
/// Ignores unrelated files (images, documents, etc.). Prefers `.lrc` over `.txt` and matching stem names.
pub fn classify(paths: &[PathBuf]) -> OwnFiles {
    let expanded = expand_paths(paths);
    let mut audio: Vec<PathBuf> = expanded.iter().filter(|p| is_audio_path(p)).cloned().collect();
    audio.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
    let lyrics_all: Vec<PathBuf> = expanded.iter().filter(|p| is_lyric_path(p)).cloned().collect();
    if audio.is_empty() {
        return OwnFiles::Empty;
    }
    let pick_lyrics = |prefer_stem: Option<&str>| {
        let score = |p: &Path| {
            let is_lrc = ext_lower(p) == "lrc";
            let matches_stem = prefer_stem.is_some_and(|stem| {
                p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(stem))
            });
            (matches_stem, is_lrc)
        };
        lyrics_all.iter().max_by_key(|p| score(p)).cloned()
    };
    if audio.len() == 1 {
        let stem = audio[0].file_stem().and_then(|s| s.to_str()).map(str::to_owned);
        let lyrics = pick_lyrics(stem.as_deref());
        OwnFiles::Backing { audio: audio.remove(0), lyrics }
    } else {
        let lyrics = pick_lyrics(None);
        OwnFiles::Stems { audio, lyrics }
    }
}

/// Leading silence frames that `os_engine::sample` keeps at the front of an MP3 with a Xing/Info + LAME header
/// (`info_frame + encoder_delay`). Used to keep MP3 stems aligned when placed next to WAV/FLAC stems.
pub fn mp3_leading_delay_frames(bytes: &[u8]) -> usize {
    let mut pos = 0usize;
    if bytes.len() >= 10 && &bytes[..3] == b"ID3" {
        let size = bytes[6..10].iter().fold(0usize, |n, &x| (n << 7) | usize::from(x & 0x7f));
        pos = 10 + size + if bytes[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let Some(h) = bytes.get(pos..pos + 4) else { return 0 };
    let version = (h[1] >> 3) & 3;
    if h[0] != 0xff || h[1] & 0xe0 != 0xe0 || version == 1 || (h[1] >> 1) & 3 != 1 || h[2] >> 4 == 0xf || (h[2] >> 2) & 3 == 3 {
        return 0;
    }
    let (mpeg1, mono) = (version == 3, h[3] >> 6 == 3);
    let side = match (mpeg1, mono) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    };
    let xing = pos + 4 + side;
    if !matches!(bytes.get(xing..xing + 4), Some(b"Xing" | b"Info")) {
        return 0;
    }
    let info_frame = if mpeg1 { 1152 } else { 576 };
    let Some(flags_bytes) = bytes.get(xing + 4..xing + 8) else { return info_frame };
    let flags = u32::from_be_bytes([flags_bytes[0], flags_bytes[1], flags_bytes[2], flags_bytes[3]]);
    let mut off = xing + 8;
    if flags & 0x1 != 0 { off += 4; }
    if flags & 0x2 != 0 { off += 4; }
    if flags & 0x4 != 0 { off += 100; }
    if flags & 0x8 != 0 { off += 4; }
    // LAME tag: 21 bytes before the packed 12-bit encoder delay + 12-bit encoder padding.
    let enc_delay = bytes.get(off + 21..off + 24)
        .filter(|_| bytes.get(off..off + 4).is_some_and(|tag| tag == b"LAME" || tag == b"Lavc" || tag == b"Lavf"))
        .map(|b| (usize::from(b[0]) << 4) | (usize::from(b[1]) >> 4))
        .unwrap_or(0);
    info_frame + enc_delay
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_backing_stems_and_mixed_folder() {
        let dir = std::env::temp_dir().join(format!("aquila-karaoke-classify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let touch = |name: &str| {
            let p = dir.join(name);
            std::fs::write(&p, b"").unwrap();
            p
        };

        // Single backing + .lrc + .txt + cover image: chooses matching .lrc.
        let song = touch("Café.wav");
        let lrc = touch("Café.lrc");
        let _txt = touch("notes.txt");
        let _jpg = touch("cover.jpg");
        assert_eq!(classify(&[dir.clone()]), OwnFiles::Backing { audio: song.clone(), lyrics: Some(lrc.clone()) });

        // Multiple stems in mixed folder ignore cover.jpg and notes.txt.
        let drums = touch("Drums.wav");
        let bass = touch("Bass.flac");
        let vox = touch("Lead Vox.mp3");
        match classify(&[dir.clone()]) {
            OwnFiles::Stems { audio, lyrics } => {
                assert_eq!(audio, vec![bass, song, drums, vox]);
                assert_eq!(lyrics, Some(lrc));
            }
            other => panic!("expected stems, got {other:?}"),
        }

        // Only non-audio files -> Empty.
        assert_eq!(classify(&[dir.join("cover.jpg"), dir.join("notes.txt")]), OwnFiles::Empty);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_filter_accepts_lmn_only() {
        assert!(is_project_path(Path::new("Show.lmn")));
        assert!(!is_project_path(Path::new("Show.zip")));
        assert!(!is_project_path(Path::new("Show.wav")));
    }

    #[test]
    fn reads_mp3_leading_delay_from_real_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../os-engine/tests/data/click_sine.mp3");
        let bytes = std::fs::read(path).expect("fixture mp3");
        let delay = mp3_leading_delay_frames(&bytes);
        // 1152 info frame + 576 LAME encoder delay.
        assert_eq!(delay, 1728);
    }

    #[test]
    fn recognizes_vocal_stem_names_and_ambiguity() {
        let paths: Vec<PathBuf> = ["Bass.wav", "Drums.wav", "Guitar.wav", "Lead Vox.wav"].into_iter().map(PathBuf::from).collect();
        assert_eq!(vocal_stem_indices(&paths), [3]);
        for name in ["vocals.wav", "vocal.flac", "voice.mp3", "01_vox.wav", "Voce principale.wav", "voci.aif", "Lead.wav", "acapella.mp3"] {
            assert!(is_vocal_stem(Path::new(name)), "{name}");
        }
        for name in ["Drums.wav", "Bass.wav", "Guitar.wav", "Piano.wav", "Backing.wav"] {
            assert!(!is_vocal_stem(Path::new(name)), "{name}");
        }
        let multi: Vec<PathBuf> = ["Lead Vocal.wav", "Backing Vocals.wav", "Drums.wav"].into_iter().map(PathBuf::from).collect();
        assert_eq!(vocal_stem_indices(&multi), [0, 1]);
    }

    #[test]
    fn skips_separation_for_backing_names_or_sibling_lrc() {
        for name in ["Song instrumental.wav", "Track_Karaoke.mp3", "My Backing.flac", "Hit minus one.wav", "Hit-minus-one.mp3", "Canzone base.wav"] {
            assert!(is_backing_name(Path::new(name)), "{name}");
        }
        for name in ["Song.wav", "Basement.wav", "Database.mp3", "Hit minus two.wav"] {
            assert!(!is_backing_name(Path::new(name)), "{name}");
        }
        let dir = std::env::temp_dir().join(format!("aquila-karaoke-lrc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("Tonight.wav");
        std::fs::write(&audio, b"").unwrap();
        assert!(!should_skip_separation(&audio));
        std::fs::write(dir.join("Tonight.lrc"), b"[00:01.00]Hello\n").unwrap();
        assert!(should_skip_separation(&audio));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn setlist_round_trips_project_stems_status_and_skips_missing() {
        let mut sl = crate::Setlist::default();
        sl.songs.push(crate::Song { title: "Saved".into(), project: Some("/tmp/saved.lmn".into()), transpose: 2, ..Default::default() });
        sl.songs.push(crate::Song { title: "Missing".into(), backing_track: Some("/tmp/gone.wav".into()), ..Default::default() });
        sl.songs.push(crate::Song { title: "Stems".into(), stems: vec!["/tmp/b.wav".into(), "/tmp/v.wav".into()], lyrics_file: Some("/tmp/s.lrc".into()), transpose: -1, ..Default::default() });
        let loaded = crate::Setlist::load(&sl.save()).unwrap();
        assert_eq!(loaded, sl);
        let exists = |p: &str| p != "/tmp/gone.wav";
        assert_eq!(song_status(&loaded.songs[0], 0, None, exists), SongStatus::Ready);
        assert_eq!(song_status(&loaded.songs[1], 1, None, exists), SongStatus::Missing);
        assert_eq!(song_status(&loaded.songs[2], 2, Some(2), exists), SongStatus::Preparing);
        assert_eq!(loaded.next_playable(Some(0), exists), Some(2));
        // Only .lmn, never .zip.
        assert!(song_from_paths(&[PathBuf::from("show.zip")]).is_none());
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn a_band_called_ace_of_base_is_no_backing_track() {
        assert!(!is_backing_name(Path::new("Ace of Base - Song.mp3")));
        assert!(is_backing_name(Path::new("Song (base).mp3")) && is_backing_name(Path::new("Base - Song.mp3")));
    }
}
