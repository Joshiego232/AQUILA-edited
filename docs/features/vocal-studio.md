# AQUILA Vocal Studio

Open **TOOLS ▸ Vocal Studio...** for a non-destructive vocal production workspace. All processing previews leave the
recorded take untouched; apply accepted results later through the project's history.

## Workspace

The Workspace section shows the analysed take, a take score with explanations, and the layout for main vocal waveform,
pitch contour, musical note grid, lyrics timeline, take lanes, vocal comp, processing chain, analysis panel and
before/after monitoring. **Analyse WAV** measures the longest WAV in the project folder or its `Recorded` folder.

## Smart Comp

Assisted take selection scores each phrase using pitch stability, timing consistency, clipping, noise floor, SNR
estimate, vocal activity, phrase completeness and transient discontinuities. The eight scoring weights are visible and
**Reset weights** returns to the balanced defaults. Suggestions keep alternatives, explanations, manual overrides and
locked selections. Intentional vibrato, expressive timing and pitch movement are not flattened — only abrupt jumps and
drift are penalised. **Accept suggestion**, **Reject / regenerate** and **Lock** control the current phrase.

## Breath Control

Breath detection uses soft level plus a noisy high zero-crossing rate over 20 ms frames, with a 40 ms minimum region.
The section builds a smooth gain envelope (attack 12 ms, release 40 ms, 3–20 dB reduction) that reduces detected breaths
while preserving natural breaths; regions remain editable.

## Mouth De-click

Short mouth noises are detected with a second-difference transient test (sensitivity 0.55, maximum 2 ms) so long
consonant and drum transients are excluded. Repair is a preview-only interpolation across the marked region; the
original stays intact.

## Vocal Auto Gain

**Compute gain curve** levels phrases to -18 dBFS with maximum +9 dB boost and -9 dB reduction, 120 ms smoothing, and
silence/noise-floor protection (blocks quieter than -55 dBFS are never boosted). The curve is drawn as bars in the
panel; gain is meant to sit before the compressor.

## Harmony Generator

Intervals: thirds, fifths, octaves, combined thirds/fifths with octave, high and low sets. `harmony_intervals` is
scale-aware (filters intervals to scale tones when a scale is supplied) and `chord_tones` picks the nearest chord tone.
Harmony voices are intended for the existing pitch-shifting infrastructure, with pan, level, formant preservation,
humanization, timing variation, MIDI control and per-voice editing; render voices to individual tracks.

## Vocal Doubler

Presets: Subtle, Modern pop, Wide chorus, Rap doubles, Backing vocal. Each defines voices, micro detune (cents), delay,
slow modulation rate/depth, stereo spread, formant shift and wet/dry. Monitor mono compatibility when widening.

## Sibilance Editor

Detects sibilant regions by high-frequency energy share on 15 ms frames. Regions can be auditioned and reduced
individually or with dynamic de-essing; frequency range, manual selection and non-destructive rendering use the
project's native processing.

## Vocal Recording Diagnostics

Heuristic technical labels only — an audio quality tool, **not** a medical or vocal-health diagnosis: input clipping,
excessive noise, insufficient recording level, possible plosives, excessive sibilance, possible microphone handling
noise and dropouts. Each result is labelled heuristic.

## Recording Presets

Fourteen starter presets with real native-processor parameters (high-pass, compressor, de-esser, pitch correction,
reverb/delay sends, trim): Pop lead, Modern rap, Trap, Drill, R&B, Dance, Nu-disco, House, Acoustic, Spoken word,
Podcast, Backing vocals, Ad-libs and Live performance.

## Lyrics Recording

The Lyrics section is a teleprompter with the current phrase, next phrase, phrase navigation, punch-in by lyric line,
repeat selected phrase and automatic take labels (`Phrase 03 - take 1`). It shares the project's lyric data with
AQUILA Remote, Release and Live.
