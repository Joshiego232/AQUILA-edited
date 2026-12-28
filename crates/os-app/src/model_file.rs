// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A file that a network inside the program needs: downloaded once, when somebody asks for it, and checked.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;

/// A file on Hugging Face, at a fixed revision.
pub(crate) struct ModelFile {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl ModelFile {
    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(self.file)
    }

    pub fn installed(&self, dir: &Path) -> bool {
        fs::metadata(self.path(dir)).is_ok_and(|m| m.is_file() && m.len() == self.size)
    }

    /// The file, once its SHA-256 is right. A damaged one goes, so that the next try downloads it again.
    pub fn read(&self, dir: &Path) -> Result<Vec<u8>> {
        let bytes = io(fs::read(self.path(dir)))?;
        self.is(dir, Sha256::digest(&bytes).as_slice())?;
        Ok(bytes)
    }

    /// As `read`, for a file that is opened from the disk: it goes by in pieces.
    pub fn check(&self, dir: &Path, stop: &AtomicBool) -> Result<()> {
        let hash = digest(&self.path(dir), stop)?;
        self.is(dir, hash.finalize().as_slice())
    }

    fn is(&self, dir: &Path, hash: &[u8]) -> Result<()> {
        if hex(hash) == self.sha256 { return Ok(()); }
        let _ = fs::remove_file(self.path(dir));
        Err("The model on this computer was damaged. Try again to download it.".into())
    }

    /// Downloads the file. It takes its place only when it is whole and its SHA-256 is right. With `resume` a connection
    /// that breaks off leaves what came, and the next try goes on from there.
    pub fn download(&self, dir: &Path, resume: bool, stop: &AtomicBool, mut progress: impl FnMut(u64)) -> Result<()> {
        let path = self.path(dir);
        let part = path.with_extension("part");
        let mut broken = false;
        let mut fetch = || {
            let had = fs::metadata(&part).map_or(0, |m| m.len());
            let (mut hash, mut count) = if resume && had > 0 && had < self.size { (digest(&part, stop)?, had) } else { (Sha256::new(), 0) };
            let mut request = ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(30))
                .timeout_read(Duration::from_secs(30))
                .build()
                .get(self.url);
            if count > 0 { request = request.set("Range", &format!("bytes={count}-")); }
            let failed = |e: &dyn std::fmt::Display| format!("The download failed: {e}");
            let response = request.call().map_err(|e| { broken = true; failed(&e) })?;
            // A server that cannot go on begins anew.
            if response.status() != 206 { (hash, count) = (Sha256::new(), 0); }
            let mut input = response.into_reader();
            let mut out = io(fs::OpenOptions::new().create(true).write(true).append(count > 0).truncate(count == 0).open(&part))?;
            let mut buf = vec![0; 1 << 16];
            while count <= self.size {
                check(stop)?;
                let n = input.read(&mut buf).map_err(|e| { broken = true; failed(&e) })?;
                if n == 0 {
                    break;
                }
                io(out.write_all(&buf[..n]))?;
                hash.update(&buf[..n]);
                count += n as u64;
                progress(count);
            }
            broken = count < self.size;
            if count != self.size || hex(hash.finalize().as_slice()) != self.sha256 {
                return Err("The downloaded model failed verification. Please try again.".into());
            }
            io(out.sync_all())
        };
        let result = io(fs::create_dir_all(dir)).and_then(|()| fetch());
        if result.is_err() && !(resume && broken) {
            let _ = fs::remove_file(&part);
        }
        result.and_then(|()| io(fs::rename(part, path)))
    }
}

fn hex(hash: &[u8]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of the file at `path` so far.
fn digest(path: &Path, stop: &AtomicBool) -> Result<Sha256> {
    let mut file = io(fs::File::open(path))?;
    let (mut hash, mut buf) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        check(stop)?;
        let n = io(file.read(&mut buf))?;
        if n == 0 { return Ok(hash); }
        hash.update(&buf[..n]);
    }
}

pub(crate) fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

pub(crate) fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) { Err("Cancelled".into()) } else { Ok(()) }
}

pub(crate) fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|e| e.to_string())
}
