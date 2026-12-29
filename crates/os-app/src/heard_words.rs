// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A song's words by ear: an audio file goes in, lines with their times come out. `os_words` hears them inside the
//! program; no sound leaves the computer. What it needs for that is downloaded once, when somebody asks for the words.
use crate::model_file::{self, ModelFile, check, io};
use os_model::lyrics::Read;
use os_words::{Ear, Song, Voice, Word};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

type Result<T> = std::result::Result<T, String>;

const NOTHING: &str = "No words were heard in this song";

/// Whisper large-v3-turbo by OpenAI (MIT), as exported to ONNX by the ONNX community, in four bits.
static FILES: [ModelFile; 3] = [
    ModelFile {
        file: "whisper-large-v3-turbo-encoder.onnx",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo_timestamped/resolve/b3f77bf9a8c4/onnx/encoder_model_q4.onnx",
        size: 425_003_939,
        sha256: "41ad35ee01012d68837d142d74de34d3bb32dc040a61817de470011219b1b1eb",
    },
    ModelFile {
        file: "whisper-large-v3-turbo-decoder.onnx",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo_timestamped/resolve/b3f77bf9a8c4/onnx/decoder_model_merged_q4.onnx",
        size: 334_207_912,
        sha256: "6bf129462f6bc8722726291e3fdbd8bc07000f66336b4ef1387d5d8d636f4186",
    },
    ModelFile {
        file: "whisper-large-v3-turbo-vocab.json",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo_timestamped/resolve/b3f77bf9a8c4/vocab.json",
        size: 1_036_558,
        sha256: "e2aa043ef015641d363d8288e7c241c85e36a5c761fb303598e0710233344387",
    },
];

/// The languages that can be chosen, each by its own name; the first is found out. Those whose letters change with their
/// neighbours, as in Arabic and Hindi, are left out: the program cannot draw them yet.
pub(crate) const LANGUAGES: [(Option<&str>, &str); 16] = [
    (None, "Automatic"), (Some("en"), "English"), (Some("it"), "Italiano"), (Some("es"), "Español"), (Some("fr"), "Français"),
    (Some("de"), "Deutsch"), (Some("pt"), "Português"), (Some("sq"), "Shqip"), (Some("nl"), "Nederlands"), (Some("pl"), "Polski"),
    (Some("tr"), "Türkçe"), (Some("ru"), "Русский"), (Some("uk"), "Українська"),
    (Some("ko"), "한국어"), (Some("ja"), "日本語"), (Some("zh"), "中文"),
];

fn open(dir: &Path, threads: usize) -> std::result::Result<Box<dyn Ear>, os_words::Error> {
    let [encoder, decoder, pieces] = FILES.each_ref().map(|file| file.path(dir));
    Ok(Box::new(os_words::Whisper::open(&encoder, &decoder, &pieces, threads)?))
}

/// What is to be heard.
pub(crate) struct Request {
    /// The song, and its singer alone if he was taken out of it: files of the same length.
    pub song: PathBuf,
    pub singer: Option<PathBuf>,
    /// Where he sings, in seconds; empty if that is not known.
    pub voice: Vec<Voice>,
    /// The language, as `it`, if somebody chose it.
    pub language: Option<&'static str>,
    /// Else the one that is likelier by itself.
    pub likely: &'static str,
}

/// How far a job is.
enum Step {
    /// Bytes that came, of all.
    Downloading(u64, u64),
    /// How much of the song was heard, from 0 to 1, and the lines so far.
    Heard(f32, Vec<Read>),
    Done(Result<Vec<Read>>),
}

/// The words of one song on their way. It stops when it is dropped.
pub(crate) struct Job {
    steps: mpsc::Receiver<Step>,
    stop: Arc<AtomicBool>,
    /// The network runs only while this is set: beside another it would want all processors and gigabytes of memory.
    go: Arc<AtomicBool>,
    /// Bytes that came and all of them, while something is downloaded.
    pub download: Option<(u64, u64)>,
    pub done: f32,
    pub lines: Vec<Read>,
}

impl Drop for Job {
    fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed); }
}

impl Job {
    /// What came since the last time: `None` while it goes on.
    pub fn news(&mut self, go: bool) -> Option<Result<Vec<Read>>> {
        self.go.store(go, Ordering::Relaxed);
        loop {
            match self.steps.try_recv() {
                Ok(Step::Downloading(count, of)) => self.download = Some((count, of)),
                Ok(Step::Heard(done, lines)) => (self.download, self.done, self.lines) = (None, done, lines),
                Ok(Step::Done(result)) => return Some(result),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => return Some(Err(NOTHING.into())),
            }
        }
    }
}

/// What hears, and the files it needs.
#[derive(Clone)]
pub(crate) struct Engine {
    dir: PathBuf,
    files: &'static [ModelFile],
    open: fn(&Path, usize) -> std::result::Result<Box<dyn Ear>, os_words::Error>,
}

#[cfg(test)]
thread_local! {
    /// The engine of a test, in place of the real one.
    pub(crate) static OTHER: std::cell::RefCell<Option<Engine>> = const { std::cell::RefCell::new(None) };
}

fn engine() -> Option<Engine> {
    #[cfg(test)]
    if let Some(other) = OTHER.with_borrow(Clone::clone) { return Some(other); }
    Some(Engine { dir: os_paths::user_dir()?.join("Words"), files: &FILES, open })
}

/// Whether the words of a song can be heard without a download.
pub(crate) fn installed() -> bool {
    engine().is_some_and(|engine| engine.files.iter().all(|file| file.installed(&engine.dir)))
}

/// How much is downloaded before the first song, in megabytes.
pub(crate) fn megabytes() -> u64 {
    model_file::megabytes(engine().map_or(0, |engine| engine.files.iter().map(|file| file.size).sum()))
}

/// Begins to hear the words of a song.
pub(crate) fn start(request: Request) -> Job {
    let (tell, steps) = mpsc::channel();
    let (stop, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let job = Job { steps, stop: stop.clone(), go: go.clone(), download: None, done: 0.0, lines: Vec::new() };
    let engine = engine();
    std::thread::spawn(move || {
        let result = engine.ok_or_else(|| "No user data folder".to_owned())
            .and_then(|engine| engine.hear(&request, &stop, &go, |step| { let _ = tell.send(step); }));
        let _ = tell.send(Step::Done(result));
    });
    job
}

impl Engine {
    fn hear(&self, request: &Request, stop: &AtomicBool, go: &AtomicBool, mut tell: impl FnMut(Step)) -> Result<Vec<Read>> {
        // The same song before, asked in the same way: nothing is heard again.
        let memory = crate::song_memory::song(&request.song, stop);
        let how = format!("{} {}", self.files.first().map_or("", |file| file.sha256.get(..12).unwrap_or(file.sha256)), request.language.map_or_else(|| format!("likely {}", request.likely), str::to_owned));
        if let Some(lines) = memory.as_ref().and_then(|memory| memory.words(&how)) { return Ok(lines); }
        let all: u64 = self.files.iter().map(|file| file.size).sum();
        let mut before = 0;
        for file in self.files {
            if !file.installed(&self.dir) {
                let mut told = 0;
                file.download(&self.dir, true, stop, |count| {
                    if count >= told + all / 400 || count == file.size {
                        told = count;
                        tell(Step::Downloading(before + count, all));
                    }
                })?;
            }
            before += file.size;
        }
        while !go.load(Ordering::Relaxed) {
            check(stop)?;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        tell(Step::Heard(0.0, Vec::new()));
        let sound = mono(&request.song)?;
        let singer = request.singer.as_deref().map_or(Ok(Vec::new()), mono)?;
        for file in self.files { file.check(&self.dir, stop)?; }
        // Two processors are left to the song that may be playing.
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(2).clamp(2, 8);
        let ear = (self.open)(&self.dir, threads).map_err(|e| e.to_string())?;
        let song = Song { sound: &sound, singer: &singer, voice: &request.voice, language: request.language, likely: Some(request.likely) };
        let words = ear.words(&song, stop, &mut |words, done| tell(Step::Heard(done, lines(words)))).map_err(|e| e.to_string())?;
        check(stop)?;
        let lines = lines(&words);
        if lines.is_empty() { return Err(NOTHING.into()); }
        if let Some(memory) = memory { memory.keep_words(&how, &lines); }
        Ok(lines)
    }
}

/// The audio file as the network hears it: one channel, at its own rate.
fn mono(path: &Path) -> Result<Vec<f32>> {
    let sample = os_engine::sample::load_shared(path).map_err(|e| format!("Could not decode the sample: {e}"))?;
    let both: Vec<f32> = sample.left.iter().zip(sample.right.iter()).map(|(l, r)| (l + r) * 0.5).collect();
    let resampler = os_stems::Resampler::new(sample.rate, os_words::RATE);
    Ok((0..resampler.frames(both.len())).map(|n| resampler.sample(&both, n)).collect())
}

/// Letters of a line that is easy to read while one sings.
const LONG: usize = 38;

/// The words as lines: a new one after a breath, after the end of a sentence, and where one would get too long.
fn lines(words: &[Word]) -> Vec<Read> {
    let mut lines = Vec::new();
    let mut from = 0;
    for k in 1..=words.len() {
        let ends = k == words.len() || {
            let (last, next) = (&words[k - 1], &words[k]);
            let pause = next.start - last.end;
            next.first || pause > 0.7 || (pause > 0.12 || k - from > 2) && last.text.ends_with(['.', '?', '!', '…'])
        };
        if ends { cut(&words[from..k], &mut lines); from = k; }
    }
    lines
}

fn letters(words: &[Word]) -> usize {
    // A sign of a script that writes syllables takes the room of two letters.
    let wide = |word: &Word| word.text.chars().map(|c| if u32::from(c) > 0x2e80 { 2 } else { 1 }).sum::<usize>() + usize::from(!word.joined);
    words.iter().map(wide).sum::<usize>().saturating_sub(1)
}

/// Halves what is too long where the singer waits longest, at a comma rather than not, near the middle.
fn cut(words: &[Word], lines: &mut Vec<Read>) {
    if words.is_empty() { return; }
    if letters(words) > LONG && words.len() > 1 {
        let all = letters(words) as f64;
        let good = |k: usize| {
            let pause = (words[k].start - words[k - 1].end).clamp(0.0, 0.7);
            let comma = if words[k - 1].text.ends_with([',', ';', ':']) { 0.35 } else { 0.0 };
            pause + comma - ((letters(&words[..k]) as f64 / all) - 0.5).abs()
        };
        let at = (1..words.len()).max_by(|a, b| good(*a).total_cmp(&good(*b))).unwrap_or(1);
        cut(&words[..at], lines);
        return cut(&words[at..], lines);
    }
    let mut text = String::new();
    for word in words {
        if !text.is_empty() && !word.joined { text.push(' '); }
        text.push_str(&word.text);
    }
    let text = text.trim_end_matches([',', '.', ';', ':', '。', '、', '，']);
    let mut letters = text.chars();
    let text = letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect());
    let (start, end) = (words[0].start, words[words.len() - 1].end);
    // Without spaces a line has no words that could light up one by one.
    let words = if words.iter().any(|w| w.joined) { Vec::new() } else { words.iter().map(|w| w.start).collect() };
    lines.push(Read { text, start: Some(start), end: Some(end.max(start + 0.3)), words });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::{Read as _, Write as _};

    pub(crate) fn word(text: &str, start: f64, end: f64) -> Word { Word { text: text.into(), start, end, sure: -0.1, joined: false, first: false } }

    /// An engine without files that hears a word where each phrase begins.
    pub(crate) fn echo() -> Engine {
        Engine { dir: PathBuf::new(), files: &[], open: |_, _| Ok(Box::new(Echo)) }
    }
    /// One that lacks a file of 760 MB.
    pub(crate) fn absent() -> Engine {
        static FILE: [ModelFile; 1] = [ModelFile { file: "no.onnx", url: "http://127.0.0.1:1/", size: 760_000_000, sha256: "" }];
        Engine { dir: PathBuf::from("/nowhere"), files: &FILE, open: |_, _| Ok(Box::new(Echo)) }
    }

    struct Echo;
    impl Ear for Echo {
        fn words(&self, song: &Song, stop: &AtomicBool, heard: &mut dyn FnMut(&[Word], f32)) -> std::result::Result<Vec<Word>, os_words::Error> {
            let mut words = Vec::new();
            for (k, voice) in song.voice.iter().enumerate() {
                // Nobody who listens is done at once.
                std::thread::sleep(std::time::Duration::from_millis(30));
                if stop.load(Ordering::Relaxed) { break; }
                let middle = (voice.0 + voice.1) / 2.0;
                words.extend([word("phrase", voice.0, middle), word(&format!("{}.", k + 1), middle, voice.1)]);
                heard(&words, voice.1 as f32 / (song.sound.len() as f32 / os_words::RATE as f32));
            }
            Ok(words)
        }
    }

    fn texts(lines: &[Read]) -> Vec<&str> { lines.iter().map(|line| line.text.as_str()).collect() }

    #[test]
    fn words_become_lines_as_they_are_sung() {
        let mut at = 0.0;
        // Every word half a second, `/` a breath before it.
        let mut song = |text: &str| -> Vec<Word> {
            text.split_whitespace().map(|w| {
                if w.starts_with('/') { at += 1.0; }
                at += 0.5;
                word(w.trim_start_matches('/'), at - 0.5, at)
            }).collect()
        };
        let lines = lines(&song("three in the morning, /still wide awake. Got a loop inside. Headphones on, one more mistake, should have gone to bed instead /oh!"));
        assert_eq!(texts(&lines), [
            "Three in the morning", "Still wide awake", "Got a loop inside", "Headphones on, one more mistake", "Should have gone to bed instead", "Oh!",
        ]);
        assert_eq!((lines[1].start, lines[1].end, lines[1].words.len()), (Some(3.0), Some(4.5), 3));
        assert!(lines.iter().all(|line| line.words.len() == line.text.split_whitespace().count() && line.words[0] == line.start.unwrap()));
        assert!(super::lines(&[]).is_empty());
        // A script without spaces is written without them, and its lines light up as a whole.
        let signs: Vec<Word> = "君の声が聞こえる".chars().enumerate().map(|(k, c)| Word { joined: k > 0, ..word(&c.to_string(), k as f64 * 0.3, k as f64 * 0.3 + 0.3) }).collect();
        let lines = super::lines(&signs);
        assert_eq!((texts(&lines), lines[0].words.len()), (vec!["君の声が聞こえる"], 0));
    }

    fn tone(dir: &Path) -> PathBuf {
        let path = dir.join("song.wav");
        os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 48_000, &[0.1; 48_000 * 4]).unwrap();
        path
    }
    fn request(song: PathBuf) -> Request { Request { song, singer: None, voice: vec![(0.2, 0.8), (1.0, 1.9)], language: None, likely: "it" } }

    /// A server that answers each of `answers` once: its status, and the bytes it sends of what it promises.
    fn server(answers: Vec<(u16, Vec<u8>, usize)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        (url, std::thread::spawn(move || answers.into_iter().map(|(status, bytes, promised)| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = vec![0; 4096];
            let n = stream.read(&mut asked).unwrap();
            let _ = write!(stream, "HTTP/1.1 {status} OK\r\nContent-Length: {promised}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(&bytes);
            String::from_utf8_lossy(&asked[..n]).to_lowercase()
        }).collect()))
    }

    #[test]
    fn a_download_that_breaks_off_goes_on_where_it_was() {
        let all: Vec<u8> = (0..200_000u32).map(|n| (n * 7 % 251) as u8).collect();
        let (url, served) = server(vec![(200, all[..120_000].to_vec(), all.len()), (206, all[120_000..].to_vec(), 80_000)]);
        let files: &'static [ModelFile] = Box::leak(Box::new([ModelFile {
            file: "net.onnx", url: url.leak(), size: all.len() as u64, sha256: format!("{:x}", Sha256::digest(&all)).leak(),
        }]));
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine { dir: dir.path().join("Words"), files, open: |_, _| Ok(Box::new(Echo)) };
        let (stop, go) = (AtomicBool::new(false), AtomicBool::new(true));
        let song = tone(dir.path());
        assert!(engine.hear(&request(song.clone()), &stop, &go, |_| ()).unwrap_err().contains("download failed"));
        assert_eq!(std::fs::metadata(engine.dir.join("net.part")).unwrap().len(), 120_000);
        let mut told = Vec::new();
        let lines = engine.hear(&request(song.clone()), &stop, &go, |step| if let Step::Downloading(count, of) = step { told.push((count, of)); }).unwrap();
        assert_eq!(texts(&lines), ["Phrase 1", "Phrase 2"]);
        assert!(told.first().is_some_and(|t| t.0 > 120_000) && told.last() == Some(&(200_000, 200_000)));
        assert!(served.join().unwrap()[1].contains("range: bytes=120000-"));
        // From now on nothing is downloaded, and a damaged file is found out.
        assert_eq!(engine.hear(&request(song.clone()), &stop, &go, |_| ()).unwrap().len(), 2);
        std::fs::write(engine.dir.join("net.onnx"), vec![0; all.len()]).unwrap();
        assert!(engine.hear(&request(song), &stop, &go, |_| ()).unwrap_err().contains("damaged"));
        assert!(!files[0].installed(&engine.dir));
    }

    #[test]
    fn words_heard_before_are_not_heard_again() {
        let dir = tempfile::tempdir().unwrap();
        crate::song_memory::PLACE.set(Some(dir.path().join("memory")));
        let song = tone(dir.path());
        let (stop, go) = (AtomicBool::new(false), AtomicBool::new(true));
        let first = echo().hear(&request(song.clone()), &stop, &go, |_| ()).unwrap();
        let deaf = Engine { open: |_, _| panic!("it listens again"), ..echo() };
        assert_eq!(deaf.hear(&request(song.clone()), &stop, &go, |_| ()).unwrap(), first);
        let other = Request { language: Some("en"), ..request(song) };
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| deaf.hear(&other, &stop, &go, |_| ()))).is_err(), "another language is heard");
        crate::song_memory::PLACE.set(None);
    }

    #[test]
    fn the_files_are_at_a_fixed_place_with_their_sums() {
        for file in &FILES {
            assert!(file.url.starts_with("https://huggingface.co/") && !file.url.contains("/main/") && file.sha256.len() == 64);
        }
        assert_eq!(model_file::megabytes(FILES.iter().map(|file| file.size).sum()), 760);
        assert!(LANGUAGES[0].0.is_none() && LANGUAGES[1..].iter().all(|language| language.0.is_some_and(|tag| tag.len() == 2)));
    }

    /// The real network and a real song: `AQUILA_WORDS` has the files, `AQUILA_SONG` is the song.
    #[test]
    #[ignore]
    fn a_real_song() {
        let (dir, song) = (std::env::var("AQUILA_WORDS").unwrap(), std::env::var("AQUILA_SONG").unwrap());
        let engine = Engine { dir: dir.into(), files: &FILES, open };
        let begin = std::time::Instant::now();
        let mut first = None;
        let lines = engine.hear(&Request { voice: Vec::new(), ..request(song.into()) }, &AtomicBool::new(false), &AtomicBool::new(true), |step| {
            if let Step::Heard(_, lines) = step && !lines.is_empty() { first.get_or_insert_with(|| begin.elapsed()); }
        }).unwrap();
        println!("the first lines after {first:?}, all after {:?}", begin.elapsed());
        for line in &lines { println!("{:7.2} {}", line.start.unwrap(), line.text); }
    }
}
