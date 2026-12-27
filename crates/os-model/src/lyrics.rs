// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The words of a song, line by line, and the `.lrc` files that carry them from one program to another.

use serde::{Deserialize, Serialize};

/// A line as the song keeps it: its times are ticks of the song.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub text: String,
    /// Where it begins and where it has been sung; none until it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<u32>,
    /// Where each of its words begins, if they were timed by themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<u32>,
}

impl Line {
    /// Moves every time of the line.
    pub fn moved(&mut self, mut to: impl FnMut(u32) -> u32) {
        self.start = self.start.map(&mut to);
        self.end = self.end.map(&mut to);
        for word in &mut self.words { *word = to(*word); }
    }
}

/// A line as a file tells it: its times are seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read { pub text: String, pub start: Option<f64>, pub end: Option<f64>, pub words: Vec<f64> }

/// `1:02.35`, `01:02:35` and `62.4` as seconds.
fn time(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let number = |t: &str| t.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    match parts[..] {
        [minutes, seconds] => Some(number(minutes)? * 60.0 + number(seconds)?),
        [minutes, seconds, hundredths] => Some(number(minutes)? * 60.0 + number(seconds)? + number(hundredths)? / 100.0),
        _ => None,
    }
}

/// The lines of an `.lrc` file, or of plain text, which has no times. Headings such as `[Chorus]` are left out, and so
/// is what an `.lrc` file says about itself.
pub fn read(text: &str) -> Vec<Read> {
    let mut lines: Vec<Read> = Vec::new();
    let mut late = 0.0;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        let mut starts = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
            match (time(tag), tag.split_once(':')) {
                (Some(at), _) => starts.push(at),
                (None, Some((name, value))) if name.trim().eq_ignore_ascii_case("offset") => late = value.trim().parse::<f64>().unwrap_or(0.0) / 1000.0,
                _ => {}
            }
            rest = after.trim_start();
        }
        // `<00:12.34>` before a word: its own time.
        let (mut words, mut plain) = (Vec::new(), String::new());
        let mut end = None;
        while let Some((before, (tag, after))) = rest.split_once('<').and_then(|(before, rest)| Some((before, rest.split_once('>')?))) {
            let Some(at) = time(tag) else { plain.push_str(before); plain.push('<'); rest = &rest[before.len() + 1..]; continue };
            plain.push_str(before);
            if after.trim().is_empty() { end = Some(at); } else { words.push(at); }
            rest = after.trim_start_matches(' ');
            if !plain.is_empty() && !plain.ends_with(' ') { plain.push(' '); }
        }
        plain.push_str(rest);
        let text = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.len() != text.split_whitespace().count() { words.clear(); }
        if text.is_empty() {
            // A time without words ends what came before.
            lines.extend(starts.into_iter().map(|at| Read { start: Some(at), ..Read::default() }));
            continue;
        }
        if starts.is_empty() { starts.extend(words.first().copied()); }
        if starts.is_empty() { lines.push(Read { text, ..Read::default() }); continue; }
        let first = starts[0];
        for at in starts {
            lines.push(Read { text: text.clone(), start: Some(at), end: end.map(|end| end + at - first), words: words.iter().map(|word| word + at - first).collect() });
        }
    }
    if lines.iter().any(|line| line.start.is_some()) {
        lines.retain(|line| line.start.is_some());
        lines.sort_by(|a, b| a.start.unwrap_or(0.0).total_cmp(&b.start.unwrap_or(0.0)));
        for line in &mut lines {
            // Its times are later than they should be by this much.
            let sooner = |at: f64| (at - late).max(0.0);
            line.start = line.start.map(sooner);
            line.end = line.end.map(sooner);
            for word in &mut line.words { *word = sooner(*word); }
        }
        for k in 1..lines.len() {
            if lines[k].text.is_empty() && !lines[k - 1].text.is_empty() { lines[k - 1].end = lines[k - 1].end.or(lines[k].start); }
        }
    }
    lines.retain(|line| !line.text.is_empty());
    lines
}

/// An `.lrc` file with these lines. Those without a time follow the last that has one.
pub fn write(lines: &[Read]) -> String {
    let stamp = |at: f64| { let hundredths = (at.max(0.0) * 100.0).round() as u64; format!("{:02}:{:02}.{:02}", hundredths / 6000, hundredths / 100 % 60, hundredths % 100) };
    let mut out = String::new();
    for (k, line) in lines.iter().enumerate() {
        if let Some(start) = line.start { out.push_str(&format!("[{}]", stamp(start))); }
        let words: Vec<&str> = line.text.split_whitespace().collect();
        if line.words.len() == words.len() && !words.is_empty() {
            out.push_str(&words.iter().zip(&line.words).map(|(word, at)| format!("<{}>{word}", stamp(*at))).collect::<Vec<_>>().join(" "));
        } else {
            out.push_str(&line.text);
        }
        out.push('\n');
        // The silence after it, where there is one.
        if let Some(end) = line.end && lines.get(k + 1).and_then(|next| next.start).is_none_or(|next| next > end + 1.0) {
            out.push_str(&format!("[{}]\n", stamp(end)));
        }
    }
    out
}

/// Sung sounds, about: groups of vowels, and one for each sign of a script that writes syllables.
pub fn syllables(text: &str) -> u32 {
    let (mut count, mut in_vowel) = (0, false);
    for c in text.chars().flat_map(char::to_lowercase) {
        let alone = ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{ac00}'..='\u{d7a3}').contains(&c);
        let vowel = "aeiouyàáâãäåæèéêëìíîïòóôõöøùúûüýÿœаеёиоуыэюяαεηιουωάέήίόύώ".contains(c);
        count += u32::from(alone || vowel && !in_vowel);
        in_vowel = vowel;
    }
    count.max(u32::from(!text.trim().is_empty()))
}

/// A stretch in which somebody sings, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phrase { pub start: f64, pub end: f64 }

/// Gives every line its time in a song whose singer sings in `phrases`: as long as its syllables need at one pace, and
/// ending where the voice does.
pub fn place(lines: &mut [Read], phrases: &[Phrase]) {
    let wanted: Vec<f64> = lines.iter().map(|line| f64::from(syllables(&line.text))).collect();
    let phrases: Vec<Phrase> = phrases.iter().copied().filter(|p| p.end > p.start).collect();
    if lines.is_empty() || phrases.is_empty() { return; }
    // Where a line may begin or end: at every breath, and inside a long phrase wherever a word may.
    let mut cuts: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    let mut spots: Vec<(usize, f64)> = vec![(0, phrases[0].start)];
    let mut sung = 0.0;
    for (k, phrase) in phrases.iter().enumerate() {
        let long = phrase.end - phrase.start;
        let parts = (long / 0.45).floor().max(1.0) as usize;
        for part in 1..=parts {
            let at = phrase.start + long * part as f64 / parts as f64;
            // A breath costs the less the longer it is.
            let breath = phrases.get(k + 1).map_or(9.0, |next| next.start - phrase.end);
            let cost = if part < parts { 0.75 } else { 0.4 * (-breath / 0.35).exp() };
            cuts.push((sung + long * part as f64 / parts as f64, cost));
            spots.push((k, at));
        }
        sung += long;
    }
    let pace = sung / wanted.iter().sum::<f64>().max(1.0);
    let (n, m) = (lines.len(), cuts.len());
    if m <= n { return; }
    // The cheapest way to end line `i` at cut `j`: `best[j]`, and from where it came.
    let mut best = vec![f64::INFINITY; m];
    best[0] = 0.0;
    let mut from = vec![vec![0usize; m]; n];
    for (i, wanted) in wanted.iter().enumerate() {
        let need = (wanted * pace).max(0.3);
        let mut next = vec![f64::INFINITY; m];
        for j in 1..m {
            for k in (0..j).rev() {
                let long = cuts[j].0 - cuts[k].0;
                if long > 5.0 * need && k + 1 < j { break; }
                if best[k].is_finite() {
                    let cost = best[k] + (long.max(0.05) / need).ln().powi(2) + cuts[j].1;
                    if cost < next[j] { (next[j], from[i][j]) = (cost, k); }
                }
            }
        }
        best = next;
    }
    // The last line ends where the singer does, or nearly.
    let mut j = (1..m).min_by(|a, b| (best[*a] + (cuts[m - 1].0 - cuts[*a].0) * 0.5).total_cmp(&(best[*b] + (cuts[m - 1].0 - cuts[*b].0) * 0.5))).unwrap_or(m - 1);
    if !best[j].is_finite() { return; }
    for i in (0..n).rev() {
        let k = from[i][j];
        let (phrase, at) = spots[k];
        // Right at the end of a phrase the next one begins it.
        let start = if at >= phrases[phrase].end - 1e-9 && k > 0 { phrases.get(phrase + 1).map_or(at, |next| next.start) } else { at };
        (lines[i].start, lines[i].end) = (Some(start), Some(spots[j].1));
        lines[i].words.clear();
        j = k;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_there_and_back() {
        let text = "\u{feff}[ar:Somebody]\n[ti:Something]\n[offset:+500]\n[00:12.50]First line\n[00:20.00][01:00.25]Comes twice\n[00:24.00]\n[00:30.00]<00:30.00>Word <00:30.60>by <00:31.10>word\n\n[Chorus]\n";
        let lines = read(text);
        assert_eq!(lines.iter().map(|l| (l.text.as_str(), l.start.unwrap())).collect::<Vec<_>>(), [("First line", 12.0), ("Comes twice", 19.5), ("Word by word", 29.5), ("Comes twice", 59.75)]);
        assert_eq!(lines[1].end, Some(23.5));
        assert_eq!(lines[2].words, [29.5, 30.1, 30.6]);
        let again = read(&write(&lines));
        assert_eq!(again.iter().map(|l| (&l.text, l.start, &l.words)).collect::<Vec<_>>(), lines.iter().map(|l| (&l.text, l.start, &l.words)).collect::<Vec<_>>());
    }

    #[test]
    fn plain_text_has_lines_and_no_times() {
        let lines = read("[Verse 1]\nHello out there\n\n  How   are you\n[Chorus: everybody]\nLa la < la\n");
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello out there", "How are you", "La la < la"]);
        assert!(lines.iter().all(|l| l.start.is_none() && l.words.is_empty()));
        assert!(read("").is_empty() && read("[Intro]\n\n").is_empty());
    }

    #[test]
    fn syllables_are_counted_in_many_languages() {
        for (text, count) in [("Hello", 2), ("strengths", 1), ("Volevo un gatto nero", 8), ("ありがとう", 5), ("Привет", 2), ("", 0), ("hm", 1)] { assert_eq!(syllables(text), count, "{text}"); }
    }

    #[test]
    fn lines_find_their_place_in_what_is_sung() {
        // Eight lines at one pace, each its own phrase but for two that are sung in one breath; a long break in between,
        // and a singer who breathes inside a line once.
        let texts = ["Under the bridge I wait for you", "Every morning", "Counting the trains that never stop here", "Oh oh", "Come home before the winter", "Before the winter comes", "And I will leave the light on for you all night", "All night"];
        let (mut at, mut phrases, mut truth) = (4.0, Vec::new(), Vec::new());
        for (k, text) in texts.iter().enumerate() {
            let long = f64::from(syllables(text)) * 0.26;
            truth.push(at);
            if k == 2 {
                phrases.push(Phrase { start: at, end: at + long * 0.55 });
                phrases.push(Phrase { start: at + long * 0.55 + 0.12, end: at + long + 0.12 });
            } else {
                phrases.push(Phrase { start: at, end: at + long });
            }
            at += long + match k { 3 => 14.0, 5 => 0.0, _ => 0.7 };
        }
        // Lines 6 and 7 run into each other.
        let joined = phrases.iter().position(|p| (p.start - truth[5]).abs() < 1e-9).unwrap();
        phrases[joined].end = phrases[joined + 1].end;
        phrases.remove(joined + 1);
        let mut lines: Vec<Read> = texts.iter().map(|text| Read { text: (*text).into(), ..Read::default() }).collect();
        place(&mut lines, &phrases);
        for (line, truth) in lines.iter().zip(&truth) {
            let start = line.start.unwrap();
            assert!((start - truth).abs() < 0.5, "{}: {start:.2} for {truth:.2}", line.text);
            assert!(line.end.unwrap() > start);
        }
        // Nobody sings, or hardly anybody: they stay as they were.
        let mut none = vec![Read { text: "One".into(), ..Read::default() }; 3];
        place(&mut none, &[]);
        assert!(none.iter().all(|l| l.start.is_none()));
    }
}
