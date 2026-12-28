# AQUILA Vocal Studio

Open **TOOLS ▸ Vocal Studio...** for non-destructive vocal tools that act on the selected audio clip (or take lane) in
the Playlist. All editing runs on a worker thread, respects locked/frozen tracks and undo history, and leaves the
original recorded WAV file untouched.

## Workspace

Shows the selected clip's analysis source, duration, and sample rate. Press **Analyse clip** to compute take metrics
(pitch stability, timing consistency, clipping-free percentage, noise floor, SNR estimate, vocal activity, phrase
completeness, discontinuity score) and the reasons behind the take score. Press **Diagnostics** to jump to the
technical recording diagnostics tab.

## Smart Comp

Select one audio clip covered by at least two aligned take lanes (up to 32 takes, up to 120 seconds) and press **Score
takes**. Vocal Studio finds shared pauses, splits the region into phrases, ranks each take per phrase, and shows a
summary. Use **Previous** / **Next** to step between phrases, **Alternative** to cycle to another ranked take, and
**Accept** to write the chosen take into the leader lane through AQUILA's comping system. Weight sliders, manual phrase
locking UI, and custom crossfade editors are not yet in this panel.

## Breath, De-click, Auto Gain, and Sibilance

Each tab acts on the single selected unlocked, forward audio clip (WAV files up to 96 MiB, up to 2 minutes selected):

- **Breath** (**Reduce breaths 6 dB**): detects quiet noisy breath regions and adds editable clip gain regions reducing
  them by 6 dB. One undo step restores the clip.
- **De-click** (**Repair clicks to new WAV**): detects short mouth clicks (second-difference test, up to 2 ms) and
  interpolates across them into a new `Vocal-<timestamp>.wav` beside the original file, switching the clip to the new
  file in one undo step. The original WAV is never overwritten.
- **Auto Gain** (**Level to −18 dBFS**): computes a smoothed gain curve (clamped ±9 dB, never boosting below −55 dBFS)
  and applies it as editable clip gain regions in one undo step.
- **Sibilance** (**Reduce sibilance 6 dB**): detects high-frequency sibilant regions and adds editable clip gain regions
  reducing them by 6 dB. One undo step restores the clip.

## Harmony

Choose one of the fixed-interval harmony sets (**thirds**, **fifths**, **octaves**, **thirds_octave**, **fifths_octave**,
**high**, **low**) to render each harmony voice with `os_dsp::stretch::whole_formant` (formants preserved) to a new
`Vocal-<timestamp>.wav` on its own new track in one undo step. Harmony uses fixed C-major scale intervals from the
helper (`[0, 2, 4, 5, 7, 9, 11]`) rather than following chord tracks or per-voice MIDI.

## Diagnostics

Shows heuristic technical recording labels computed by **Analyse clip**: input clipping, excessive noise, low recording
level, possible plosives, excessive sibilance, possible microphone handling noise, and dropouts. These are heuristic
audio-quality indicators only, **not** a medical or vocal-health diagnosis.

## Presets

Fourteen starter recording presets (**Pop lead**, **Modern rap**, **Trap**, **Drill**, **R&B**, **Dance**, **Nu-disco**,
**House**, **Acoustic**, **Spoken word**, **Podcast**, **Backing vocals**, **Ad-libs**, **Live performance**). Clicking
a preset appends a real chain of built-in effects (`ML Vocal Tune` when enabled, `ML EQ` low cut, `ML Limiter`,
`ML De-Esser`, optional `ML Delay`, and `ML Reverb`) to the selected mixer insert in one undo step, leaving existing
slots untouched. If a slot is missing or the strip is full, no partial chain is added.

## Not in this build

- Dedicated **Doubler** and **Lyrics** teleprompter tabs (removed from the panel until wired).
- Key/scale-aware harmony following a project harmony track, per-voice pan/level/humanization editors, or audition
  before applying.
- Manual per-region editing inside the Vocal Studio panel (clip gain regions can be edited on the clip itself in the
  Playlist).
