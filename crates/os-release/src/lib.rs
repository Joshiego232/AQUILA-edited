// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Release: offline audio measurement, metadata, lyric formats, artwork inspection and release packaging.
//!
//! The measurement code follows the principles of ITU-R BS.1770-4 / EBU R128 (K-weighting, 400 ms blocks with 75 %
//! overlap, absolute and relative gating, true peak by oversampling) and is tested against synthetic signals. It does
//! not claim certified compliance; results are estimates and are reported with that caveat.
//! No third-party audio, image or packaging code is required beyond `sha2` (already used by the project).

pub mod analysis;
pub mod artwork;
pub mod deliverables;
pub mod lyrics;
pub mod metadata;
pub mod package;
pub mod preview;

pub use analysis::{analyze, Analysis, Audio};
pub use artwork::{ArtworkInfo, inspect as inspect_artwork};
pub use lyrics::{Format as LyricFormat, LyricLine, LyricsDoc};
pub use metadata::Metadata;
pub use package::{PackageFile, ReleasePackage};
