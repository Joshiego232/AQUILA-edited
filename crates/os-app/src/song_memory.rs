// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the networks found in a song is kept, so the same song is never worked on twice: its stems and its words, in
//! `Song memory` of the user's folder, which can be thrown away. A song is known by what is in its file, whatever its name and place.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use os_model::lyrics::Read;
use sha2::{Digest, Sha256};

use crate::app::App;

#[cfg(test)]
thread_local! {
    /// The folder of a test. Without one nothing is kept.
    pub(crate) static PLACE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn place() -> Option<PathBuf> {
    #[cfg(test)]
    { PLACE.with_borrow(Clone::clone) }
    #[cfg(not(test))]
    { Some(os_paths::user_dir()?.join("Song memory")) }
}

/// One song's folder: made only when something is kept in it.
#[derive(Clone)]
pub(crate) struct Song(PathBuf);

/// The song in `file`; `None` if it cannot be read, or `stop` was set.
pub(crate) fn song(file: &Path, stop: &AtomicBool) -> Option<Song> {
    let place = place()?;
    let mut from = fs::File::open(file).ok()?;
    let mut sum = Sha256::new();
    let mut part = vec![0u8; 1 << 20];
    loop {
        if stop.load(Ordering::Relaxed) { return None; }
        match std::io::Read::read(&mut from, &mut part).ok()? {
            0 => break,
            count => sum.update(&part[..count]),
        }
    }
    Some(Song(place.join(format!("{:x}", sum.finalize()))))
}

impl Song {
    /// Puts the `stems` that `model` made of it into `out`, or none of them. Whether they were all there.
    pub fn stems(&self, model: &str, stems: &[&str], out: &Path) -> bool {
        let kept: Vec<PathBuf> = stems.iter().map(|stem| self.0.join(format!("{model} {stem}.wav"))).collect();
        if kept.is_empty() || !kept.iter().all(|file| file.is_file()) { return false; }
        if kept.iter().zip(stems).all(|(file, stem)| fs::copy(file, out.join(format!("{stem}.wav"))).is_ok()) { return true; }
        for stem in stems { let _ = fs::remove_file(out.join(format!("{stem}.wav"))); }
        false
    }

    /// Keeps what `model` made: a copy, which shares its place on the disk where the disk can do that.
    pub fn keep_stems(&self, model: &str, stems: &[&str], out: &Path) {
        for stem in stems {
            let (from, to) = (out.join(format!("{stem}.wav")), self.0.join(format!("{model} {stem}.wav")));
            if to.is_file() { continue; }
            if !self.put(&to, |part| fs::copy(&from, part).map(|_| ())) { return; }
        }
    }

    /// The words that `how` heard in it.
    pub fn words(&self, how: &str) -> Option<Vec<Read>> {
        let lines: Vec<Line> = serde_json::from_slice(&fs::read(self.0.join(format!("words {how}.json"))).ok()?).ok()?;
        (!lines.is_empty()).then(|| lines.into_iter().map(|(text, start, end, words)| Read { text, start, end, words }).collect())
    }

    pub fn keep_words(&self, how: &str, lines: &[Read]) {
        let lines: Vec<Line> = lines.iter().map(|line| (line.text.clone(), line.start, line.end, line.words.clone())).collect();
        let Ok(text) = serde_json::to_vec(&lines) else { return };
        self.put(&self.0.join(format!("words {how}.json")), |part| fs::write(part, &text));
    }

    /// Whole or not at all: a file that was broken off is never taken for the song's.
    fn put(&self, to: &Path, write: impl FnOnce(&Path) -> std::io::Result<()>) -> bool {
        let part = to.with_extension(format!("{}.part", std::process::id()));
        let done = fs::create_dir_all(&self.0).and_then(|()| write(&part)).and_then(|()| fs::rename(&part, to)).is_ok();
        if !done { let _ = fs::remove_file(&part); }
        done
    }
}

/// How many songs there are, and their bytes.
fn size() -> (usize, u64) {
    let read = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten();
    place().map_or((0, 0), |place| read(&place).fold((0, 0), |(songs, bytes), song| {
        (songs + 1, bytes + read(&song.path()).filter_map(|file| file.metadata().ok()).map(|file| file.len()).sum::<u64>())
    }))
}

/// Settings > File > Clear song memory.
pub(crate) fn ask_clear(app: &mut App) {
    use crate::dialog::{Answer, Kind, Msg, Then, spans};
    let (songs, bytes) = size();
    if songs == 0 { return app.tell(Kind::Info, "Song memory", spans(&["Nothing is remembered yet"])); }
    let text = format!("Forget the stems and words of {songs} songs ({:.1} GB)? Saved projects keep theirs.", bytes as f64 / 1e9);
    app.show_msg(Msg::new(Kind::Question, "Song memory", spans(&[&text]), &[Answer::Yes, Answer::No], Then::ClearSongMemory));
}

pub(crate) fn clear(app: &mut App) {
    let Some(place) = place().filter(|place| place.is_dir()) else { return };
    app.state.message = Some(match fs::remove_dir_all(&place) {
        Ok(()) => "Song memory cleared".into(),
        Err(e) => format!("Could not clear the song memory: {e}"),
    });
    app.invalidate();
}

/// Text, start, end, and the start of every word: seconds.
type Line = (String, Option<f64>, Option<f64>, Vec<f64>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_known_by_what_is_in_it() {
        let dir = tempfile::tempdir().unwrap();
        PLACE.set(Some(dir.path().join("memory")));
        let go = AtomicBool::new(false);
        let (one, same, other) = (dir.path().join("one.mp3"), dir.path().join("renamed.mp3"), dir.path().join("other.mp3"));
        fs::write(&one, b"a song").unwrap();
        fs::write(&same, b"a song").unwrap();
        fs::write(&other, b"another").unwrap();
        let made = dir.path().join("made");
        fs::create_dir_all(&made).unwrap();
        for stem in ["vocals", "drums"] { fs::write(made.join(format!("{stem}.wav")), stem).unwrap(); }
        song(&one, &go).unwrap().keep_stems("four", &["vocals", "drums"], &made);
        let out = dir.path().join("out");
        fs::create_dir_all(&out).unwrap();
        let again = song(&same, &go).unwrap();
        assert!(!again.stems("four", &["vocals", "bass"], &out) && fs::read_dir(&out).unwrap().next().is_none(), "all or none");
        assert!(!again.stems("six", &["vocals"], &out), "another network's are others");
        assert!(again.stems("four", &["vocals", "drums"], &out));
        assert_eq!(fs::read(out.join("vocals.wav")).unwrap(), b"vocals");
        assert!(!song(&other, &go).unwrap().stems("four", &["vocals"], &out));
        let lines = vec![Read { text: "Una riga".into(), start: Some(1.25), end: Some(2.5), words: vec![1.25, 1.75] }];
        again.keep_words("auto it", &lines);
        assert_eq!(song(&one, &go).unwrap().words("auto it"), Some(lines));
        assert_eq!(again.words("en"), None, "another language is another question");
        assert!(song(&one, &AtomicBool::new(true)).is_none());
        assert_eq!(size().0, 1);
        let mut app = App::new(None);
        clear(&mut app);
        assert!(size() == (0, 0) && one.is_file() && out.join("vocals.wav").is_file(), "only the memory goes");
        PLACE.set(None);
    }
}
