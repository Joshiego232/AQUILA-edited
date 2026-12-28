# AQUILA Release

Release is AQUILA's preparation workspace for getting a finished song ready for distribution. Open **TOOLS ▸ Release...**
and use its eight sections.

## Overview

Shows the release title and artist, BPM and key, the analysed source, how many deliverables are selected, the lyric line
count and the loaded artwork. **Read from project** copies the title, artist and genre from the song.

## Audio analysis

Press **Analyse master** to measure the project's longest rendered or recorded WAV offline. Release reports:

- Integrated, short-term and momentary loudness (LUFS), loudness range (LU), true peak (dBTP) and sample peak (dBFS).
- RMS, crest factor, DC offset, stereo correlation, stereo balance, mono compatibility (mono loss).
- Clipping count and timestamps, leading and trailing silence, sample rate, bit depth and a seven-band frequency
  distribution graph.

The measurements follow ITU-R BS.1770 / EBU R128 principles (K-weighting, 400 ms blocks with 75 % overlap, -70 LUFS
absolute gate, -10 LU gate, 10–95 % loudness range, 4x-oversampled true peak). They are offline estimates, not a
certified meter, and the panel says so.

## Streaming preview

Choose a target (streaming -14 LUFS, Apple estimate -16, Spotify estimate -14, YouTube estimate -14, club -9, broadcast
EBU R128 -23, or custom) and toggle **Original** vs **Normalized (estimate)**, **Mono** and **Small speaker**. The panel
shows the estimated gain adjustment and the true-peak ceiling limit; the master is never modified by preview settings.
Platform profiles are estimates from commonly published targets — verify current official documentation before relying on
exact platform behavior.

## Deliverables

Select from distribution master, high-resolution master, CD master, instrumental, acapella, clean version, explicit
version, performance backing track, TV mix, stems, individual tracks and preview snippets. The preset list records
sample rate, bit depth, dither and format. Track and bus roles are lead vocal, background vocals, ad-libs, drums, bass,
instruments, effects and other. Clean versions need your own defined censor regions or approved alternate takes;
automatic explicit-lyric detection is not claimed.

## Metadata

Release shows and validates artist, featuring artists, title, release title, version, songwriters, composers,
producers, mixing and mastering engineers, label, copyrights, ISRC, UPC/EAN, release date, genre, language, explicit
content, BPM, musical key, credits and royalty split notes. ISRC and UPC/EAN shapes and check digits are checked; no
identifiers are generated for you. **Export JSON**, **Export CSV** and **Export TXT** write the metadata to the project's
`Releases` folder. Title, artist and genre are edited in **Project info** (F11); the other fields are read from the project
and validated here.

## Lyrics

Shows the project's karaoke lyrics with line and word timing, timing offset and validation. Export or import TXT, LRC,
Enhanced LRC, SRT, WebVTT and TTML. Validation reports overlapping timestamps, invalid durations and missing lyrics.
Acceptance by distributors is not guaranteed.

## Artwork

**Find artwork** scans the project's data folder for a PNG or JPEG cover. Release inspects resolution, aspect ratio, color
space and bit depth, warns about non-square or small images, recommends square export sizes and previews the artwork next
to the artist and title. Square crop and JPEG/PNG export settings are described in the panel; release requires
1400×1400 or larger and an RGB source.

## Export package

**Build release package** writes `Artist - Title/` under the project's `Releases` folder with these folders: Masters,
Instrumental, Acapella, Performance, Stems, Artwork, Lyrics, Metadata, Reports and Checksums. Existing rendered or
recorded WAVs are copied unchanged into Masters/Stems; metadata (JSON, CSV, text), lyrics (LRC, TTML, TXT) and artwork
are included. It writes `Reports/quality-control.txt`, `Checksums/SHA256SUMS.txt` (SHA-256 of every file) and a ZIP archive
beside the folder. An existing package folder is never overwritten — a numbered name is used. Missing media and missing
deliverable roles are listed in the QC report rather than invented.
