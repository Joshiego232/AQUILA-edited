// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lyric documents with line/word timing and import/export for TXT, LRC, Enhanced LRC, SRT, WebVTT and TTML.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Word {
    pub text: String,
    pub start: Option<f64>,
    pub end: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LyricLine {
    pub text: String,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub singer: Option<String>,
    pub translation: Option<String>,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Txt,
    Lrc,
    EnhancedLrc,
    Srt,
    Vtt,
    Ttml,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LyricsDoc {
    pub title: Option<String>,
    pub offset_secs: f64,
    pub lines: Vec<LyricLine>,
}

impl LyricsDoc {
    pub fn plain(text: &str) -> Self {
        let lines = text.lines().map(|l| LyricLine { text: l.trim_end().to_owned(), ..Default::default() }).collect();
        LyricsDoc { lines, ..Default::default() }
    }

    /// Validation: overlapping timestamps, invalid durations, missing lyrics.
    pub fn validate(&self) -> Vec<String> {
        let mut out = Vec::new();
        let non_empty: Vec<(usize, &LyricLine)> = self.lines.iter().enumerate().filter(|(_, l)| !l.text.trim().is_empty()).collect();
        if non_empty.is_empty() {
            out.push("No lyrics: add lines or import a lyric file".into());
            return out;
        }
        let mut prev_end: Option<(usize, f64)> = None;
        for (i, line) in &non_empty {
            let start = line.start;
            if let (Some(s), Some(e)) = (line.start, line.end) {
                if e < s {
                    out.push(format!("Line {} has an invalid duration (ends before it starts)", i + 1));
                }
            }
            if let Some(s) = start {
                if let Some((pi, pe)) = prev_end {
                    if s < pe - 1e-6 {
                        out.push(format!("Line {} overlaps line {} (starts at {:.2} s before {:.2} s)", i + 1, pi + 1, s, pe));
                    }
                }
                prev_end = Some((*i, line.end.unwrap_or(s)));
            }
            for w in &line.words {
                if let (Some(ws), Some(we)) = (w.start, w.end) {
                    if we < ws {
                        out.push(format!("Line {} has a word with an invalid duration", i + 1));
                    }
                }
            }
        }
        out
    }

    /// Shift every timing by `offset_secs` (negative values pull earlier; results never go below zero).
    pub fn apply_offset(&mut self, offset_secs: f64) {
        self.offset_secs += offset_secs;
        let shift = offset_secs;
        for l in &mut self.lines {
            if let Some(s) = &mut l.start { *s = (*s + shift).max(0.0); }
            if let Some(e) = &mut l.end { *e = (*e + shift).max(0.0); }
            for w in &mut l.words {
                if let Some(s) = &mut w.start { *s = (*s + shift).max(0.0); }
                if let Some(e) = &mut w.end { *e = (*e + shift).max(0.0); }
            }
        }
    }

    /// Current line index at `time`.
    pub fn current_line(&self, time: f64) -> Option<usize> {
        let mut cur = None;
        for (i, l) in self.lines.iter().enumerate() {
            if let Some(s) = l.start {
                if s <= time + 0.05 {
                    cur = Some(i);
                }
            }
        }
        cur
    }

    pub fn export(&self, format: Format) -> String {
        match format {
            Format::Txt => self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n") + "\n",
            Format::Lrc => self.export_lrc(false),
            Format::EnhancedLrc => self.export_lrc(true),
            Format::Srt => self.export_srt(false),
            Format::Vtt => self.export_srt(true),
            Format::Ttml => self.export_ttml(),
        }
    }

    fn export_lrc(&self, enhanced: bool) -> String {
        let mut out = String::new();
        if let Some(t) = &self.title { out.push_str(&format!("[ti:{}]\n", t)); }
        if self.offset_secs != 0.0 { out.push_str(&format!("[offset:{:.0}]\n", self.offset_secs * 1000.0)); }
        for l in &self.lines {
            if l.text.trim().is_empty() && l.start.is_none() { continue; }
            if let Some(s) = l.start {
                out.push_str(&format!("[{}]", lrc_time(s)));
                if enhanced && !l.words.is_empty() {
                    for w in &l.words {
                        if let Some(ws) = w.start {
                            out.push_str(&format!("<{}>{}", lrc_time(ws), w.text));
                        } else {
                            out.push_str(&w.text);
                        }
                    }
                } else {
                    out.push_str(&l.text);
                }
                out.push('\n');
            } else {
                out.push_str(&l.text);
                out.push('\n');
            }
        }
        out
    }

    fn export_srt(&self, vtt: bool) -> String {
        let mut out = String::new();
        if vtt { out.push_str("WEBVTT\n\n"); }
        let mut n = 1;
        for l in &self.lines {
            let (Some(s), Some(e)) = (l.start, l.end.or(l.start.map(|s| s + 3.0))) else { continue };
            out.push_str(&format!("{}\n{} --> {}\n{}\n\n", n, srt_time(s, vtt), srt_time(e.max(s), vtt), l.text));
            n += 1;
        }
        out
    }

    fn export_ttml(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tt xmlns=\"http://www.w3.org/ns/ttml\" xml:lang=\"en\">\n  <body>\n    <div>\n");
        for l in &self.lines {
            let Some(s) = l.start else { continue };
            let e = l.end.unwrap_or(s + 3.0).max(s);
            out.push_str(&format!("      <p begin=\"{}\" end=\"{}\">{}</p>\n", ttml_time(s), ttml_time(e), xml_escape(&l.text)));
        }
        out.push_str("    </div>\n  </body>\n</tt>\n");
        out
    }

    /// Import `format` from text. Unrecognized lines are kept as plain lines so no lyrics are lost.
    pub fn import(text: &str, format: Format) -> Self {
        match format {
            Format::Txt => Self::plain(text),
            Format::Lrc | Format::EnhancedLrc => parse_lrc(text),
            Format::Srt => parse_cues(text, false),
            Format::Vtt => parse_cues(text, true),
            Format::Ttml => parse_ttml(text),
        }
    }
}

fn lrc_time(sec: f64) -> String {
    let total_cs = (sec.max(0.0) * 100.0).round() as u64;
    format!("{:02}:{:05.2}", total_cs / 6000, (total_cs % 6000) as f64 / 100.0)
}

fn srt_time(sec: f64, vtt: bool) -> String {
    let ms = (sec.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, milli) = (ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000);
    if vtt { format!("{h:02}:{m:02}:{s:02}.{milli:03}") } else { format!("{h:02}:{m:02}:{s:02},{milli:03}") }
}

fn ttml_time(sec: f64) -> String {
    let ms = (sec.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000)
}

fn parse_clock(s: &str) -> Option<f64> {
    // Accepts HH:MM:SS.mmm , MM:SS.mm and seconds.
    let s = s.trim().replace(',', ".");
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        let mut total = 0.0;
        for p in &parts {
            total = total * 60.0 + p.parse::<f64>().ok()?;
        }
        Some(total)
    } else {
        s.parse::<f64>().ok()
    }
}

fn parse_lrc(text: &str) -> LyricsDoc {
    let mut doc = LyricsDoc::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() { continue; }
        let mut stamps = Vec::new();
        let mut rest = line;
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if let Some(v) = tag.strip_prefix("ti:") {
                doc.title = Some(v.to_owned());
            } else if let Some(v) = tag.strip_prefix("offset:") {
                doc.offset_secs = v.parse::<f64>().unwrap_or(0.0) / 1000.0;
            } else if let Some(t) = parse_clock(tag) {
                stamps.push(t);
            }
        }
        if stamps.is_empty() {
            if rest.is_empty() {
                continue;
            }
            doc.lines.push(LyricLine { text: line.to_owned(), ..Default::default() });
            continue;
        }
        // Enhanced LRC word stamps inside the text.
        let mut words = Vec::new();
        let mut plain = String::new();
        let mut word_start: Option<f64> = None;
        let mut cur = String::new();
        let mut i = 0;
        let bytes = rest.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'<' {
                if let Some(end) = rest[i..].find('>') {
                    let tag = &rest[i + 1..i + end];
                    if let Some(t) = parse_clock(tag) {
                        if let Some(ws) = word_start.take() {
                            if !cur.is_empty() {
                                words.push(Word { text: std::mem::take(&mut cur), start: Some(ws), end: Some(t) });
                            }
                        }
                        word_start = Some(t);
                        i += end + 1;
                        continue;
                    }
                }
            }
            let ch = rest[i..].chars().next().unwrap();
            cur.push(ch);
            plain.push(ch);
            i += ch.len_utf8();
        }
        if let Some(ws) = word_start {
            if !cur.is_empty() {
                words.push(Word { text: cur, start: Some(ws), end: None });
            }
        }
        for (n, st) in stamps.iter().enumerate() {
            let mut l = LyricLine { text: plain.clone(), start: Some(*st), end: None, words: words.clone(), ..Default::default() };
            if l.words.is_empty() && !rest.is_empty() {
                // plain line: no word timing
            }
            let _ = n;
            doc.lines.push(l);
        }
    }
    doc.lines.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    for i in 0..doc.lines.len() {
        if let Some(next) = doc.lines.get(i + 1).and_then(|l| l.start) {
            if doc.lines[i].end.is_none() {
                doc.lines[i].end = Some(next);
            }
        }
    }
    doc
}

fn parse_cues(text: &str, vtt: bool) -> LyricsDoc {
    let mut doc = LyricsDoc::default();
    let mut cur: Option<LyricLine> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if let Some(l) = cur.take() { doc.lines.push(l); }
            continue;
        }
        if vtt && line.starts_with("WEBVTT") { continue; }
        if line.contains("-->") {
            if let Some(l) = cur.take() { doc.lines.push(l); }
            let mut parts = line.split("-->");
            let a = parts.next().unwrap_or("");
            let b = parts.next().unwrap_or("").split_whitespace().next().unwrap_or("");
            cur = Some(LyricLine { start: parse_clock(a), end: parse_clock(b), ..Default::default() });
        } else if let Some(l) = cur.as_mut() {
            if !l.text.is_empty() { l.text.push('\n'); }
            l.text.push_str(line);
        } else if line.chars().all(|c| c.is_ascii_digit()) {
            // SRT cue number
        } else {
            doc.lines.push(LyricLine { text: line.to_owned(), ..Default::default() });
        }
    }
    if let Some(l) = cur.take() { doc.lines.push(l); }
    doc
}

fn parse_ttml(text: &str) -> LyricsDoc {
    let mut doc = LyricsDoc::default();
    let mut rest = text;
    while let Some(p) = rest.find("<p") {
        rest = &rest[p..];
        let Some(gt) = rest.find('>') else { break };
        let attrs = &rest[..gt];
        let attr = |name: &str| -> Option<f64> {
            let pat = format!("{name}=\"");
            let start = attrs.find(&pat)? + pat.len();
            let end = attrs[start..].find('"')?;
            parse_clock(&attrs[start..start + end])
        };
        let start = attr("begin");
        let end = attr("end");
        let body_start = gt + 1;
        let body_end = rest[body_start..].find("</p>").map(|i| body_start + i).unwrap_or(rest.len());
        let inner = &rest[body_start..body_end];
        // strip inner tags
        let mut plain = String::new();
        let mut in_tag = false;
        for c in inner.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => plain.push(c),
                _ => {}
            }
        }
        let plain = xml_unescape(plain.trim());
        if !plain.is_empty() || start.is_some() {
            doc.lines.push(LyricLine { text: plain, start, end, ..Default::default() });
        }
        rest = &rest[body_end..];
    }
    doc
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> LyricsDoc {
        LyricsDoc {
            title: Some("Test".into()),
            offset_secs: 0.0,
            lines: vec![
                LyricLine { text: "First line".into(), start: Some(1.0), end: Some(4.0), words: vec![Word { text: "First ".into(), start: Some(1.0), end: None }, Word { text: "line".into(), start: Some(2.0), end: None }], ..Default::default() },
                LyricLine { text: "Second line".into(), start: Some(4.5), end: Some(7.0), ..Default::default() },
            ],
        }
    }

    #[test]
    fn lrc_round_trip_keeps_timing_and_word_timings() {
        let d = doc();
        let lrc = d.export(Format::Lrc);
        assert!(lrc.contains("[00:01.00]First line"));
        assert!(lrc.contains("[00:04.50]Second line"));
        let back = LyricsDoc::import(&lrc, Format::Lrc);
        assert_eq!(back.lines.len(), 2);
        assert_eq!(back.lines[0].start, Some(1.0));
        assert_eq!(back.lines[1].start, Some(4.5));
        let enhanced = d.export(Format::EnhancedLrc);
        assert!(enhanced.contains("<00:01.00>First "));
        let back = LyricsDoc::import(&enhanced, Format::EnhancedLrc);
        assert_eq!(back.lines[0].words.len(), 2);
        assert_eq!(back.lines[0].words[1].start, Some(2.0));
    }

    #[test]
    fn subtitle_and_ttml_formats_export_and_import() {
        let d = doc();
        let srt = d.export(Format::Srt);
        assert!(srt.contains("00:00:01,000 --> 00:00:04,000"));
        let back = LyricsDoc::import(&srt, Format::Srt);
        assert_eq!(back.lines.len(), 2);
        assert_eq!(back.lines[0].start, Some(1.0));
        let vtt = d.export(Format::Vtt);
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:00:04.500 --> 00:00:07.000"));
        let back = LyricsDoc::import(&vtt, Format::Vtt);
        assert_eq!(back.lines.len(), 2);
        let ttml = d.export(Format::Ttml);
        assert!(ttml.contains("<p begin=\"00:00:01.000\" end=\"00:00:04.000\">First line</p>"));
        let back = LyricsDoc::import(&ttml, Format::Ttml);
        assert_eq!(back.lines.len(), 2);
        assert_eq!(back.lines[1].text, "Second line");
        let txt = d.export(Format::Txt);
        assert_eq!(txt, "First line\nSecond line\n");
        assert_eq!(LyricsDoc::import(&txt, Format::Txt).lines[1].text, "Second line");
    }

    #[test]
    fn validation_finds_overlaps_bad_durations_and_missing_lyrics() {
        let empty = LyricsDoc::default();
        assert!(empty.validate()[0].contains("No lyrics"));
        let bad = LyricsDoc {
            lines: vec![
                LyricLine { text: "One".into(), start: Some(1.0), end: Some(5.0), ..Default::default() },
                LyricLine { text: "Two".into(), start: Some(4.0), end: Some(9.0), ..Default::default() },
                LyricLine { text: "Three".into(), start: Some(10.0), end: Some(9.0), ..Default::default() },
            ],
            ..Default::default()
        };
        let v = bad.validate();
        assert!(v.iter().any(|s| s.contains("overlaps")));
        assert!(v.iter().any(|s| s.contains("invalid duration")));
        let mut shifted = doc();
        shifted.apply_offset(-2.0);
        assert_eq!(shifted.lines[0].start, Some(0.0));
        assert_eq!(shifted.lines[1].start, Some(2.5));
        assert_eq!(shifted.current_line(2.0), Some(0));
        assert_eq!(shifted.current_line(5.0), Some(1));
    }
}
