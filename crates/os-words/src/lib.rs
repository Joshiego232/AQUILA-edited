// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What is sung or said in a sound, word by word, and when: for the karaoke's words when nobody has them written down.
//! Nothing leaves the computer: the network runs here, from a file that is downloaded once.

use std::sync::atomic::AtomicBool;

mod mel;
mod whisper;

pub use whisper::Whisper;

/// The rate the networks hear at.
pub const RATE: u32 = 16_000;

/// A word as it was heard, from `start` to `end` in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
    /// How sure the network is of it: the logarithm of a share, 0 when there is no doubt.
    pub sure: f32,
    /// Written against the one before it, in a language without spaces.
    pub joined: bool,
    /// It begins a phrase.
    pub first: bool,
}

/// From when to when somebody sings, in seconds.
pub type Voice = (f64, f64);

/// What is to be heard.
pub struct Song<'a> {
    /// The song, at `RATE`: words are easier to tell in it than in the singer's voice taken out of it.
    pub sound: &'a [f32],
    /// Its singer alone, if there is that: it tells the language.
    pub singer: &'a [f32],
    /// Where he sings, in order; empty if that is not known.
    pub voice: &'a [Voice],
    /// The language, as `it`, if somebody said it.
    pub language: Option<&'a str>,
    /// Else one that is likelier than the others.
    pub likely: Option<&'a str>,
}

/// Something that hears words.
pub trait Ear: Send {
    /// The words of `song` as far as `stop` lets it. `heard` is told the words so far and how much of the sound was heard,
    /// from 0 to 1.
    fn words(&self, song: &Song, stop: &AtomicBool, heard: &mut dyn FnMut(&[Word], f32)) -> Result<Vec<Word>, Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The file is not the network it should be, or it could not be run.
    Model(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Error::Model(why) = self;
        f.write_str(why)
    }
}

impl std::error::Error for Error {}
