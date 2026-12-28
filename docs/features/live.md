# AQUILA Live

Open **TOOLS ▸ Live...** for a full-screen performance interface with large, high-contrast touch targets and no
unnecessary animation. Live is built for modest hardware and predictable audio: it never claims zero latency or
guaranteed feedback prevention.

## Live workspace

Top strip: current song, next song, position and length, BPM, key (with transpose), remaining show time and setlist
total. Large **Prev**, **Start**, **Stop** and **Next** transport buttons sit above a clearly separated **EMERGENCY**
row: **Mute all mics**, **Stop backing**, **Bypass FX**, **Mute master** and **Restore** with smooth gain ramps.

## Microphone mixer

At least four independent channels when the device exposes enough separate inputs. Per channel: input, digital trim,
level meter, peak hold, mute, solo, pan, high-pass, gate, denoise, 3-band EQ, compressor, de-esser, pitch correction
with key/scale, reverb and delay sends, output routing, monitoring, record arm and preset. The panel states that
digital trim is not physical preamp gain and that channels summed by an external analog mixer cannot be separated in
software.

## Low-latency mode

Shows sample rate, buffer frames and buffer time, device-reported latency, estimated total latency (buffer twice plus
non-bypassed plugin frames), CPU load, buffer underruns and overruns. Optional high-latency plugins can be bypassed
while preserving routing; **Recover lightweight chain** bypasses them and uses a safer buffer. Overload warns before
failure. Reported and estimated latency are shown separately.

## Setlist manager

Create, save and load setlists (`Setlists/live.aqlset` in the project data folder), reorder and duplicate songs. Each
song stores duration, BPM, key, transpose, lyrics, backing track, stems, click track, count-in bars and notes. Missing
assets are flagged gracefully without stopping the current performance. Automatic next-song preparation and optional
automatic or manual transitions are configured per setlist (`auto_advance`, `auto_transition_secs`).

## Live backing tracks

Stereo backing, multitrack stems, independent stem levels, click routed to headphones, separate audience/performer
outputs where supported, guide vocals, count-in cues, tempo/key changes, loop sections, fades and emergency stop use the
project's existing playback and export infrastructure.

## Feedback management

Conservative narrowband resonance monitoring detects a spectrum bin at least 8x the mean, keeps at most 4 adaptive
notches with at most 9 dB attenuation, and ignores moving harmonic content. Manual notches, bypass and reset are
available. The panel warns that guaranteed prevention is not claimed and never generates calibration noise.

## Live lyrics

Full-screen lyrics with previous/current/next lines, current line highlight, adjustable font size, high-contrast mode,
manual and automatic scrolling, mirrored teleprompter mode, singer-specific colours, audience view and external
display support.

## Soundboard

Two banks of 16 pads (expandable): custom audio file, name, colour, volume, one-shot / hold / toggle / loop, fade,
keyboard shortcut, MIDI mapping and output assignment. Preload planning marks pads with files ready without blocking
the audio callback. `1 2 3 4 Q W E R A S D F Z X C V` are the default pad keys.

## Live multitrack recording

Records microphone inputs, processed channels, backing tracks, master output and separate audience/monitor mixes using
the existing disk recording infrastructure. Shows automatic session name, elapsed time, remaining storage estimate,
disk-write warnings and a recoverable partial-file list; post-performance project creation follows the same sessions.

## Emergency controls

Each emergency action saves the previous state once; Restore brings it back with smooth ramps so gain never jumps.
Emergency mute stays at the top level of the panel.

## Remote integration

AQUILA Remote devices need explicit grants. Actions map to permissions: setlist navigation, playback, microphone
levels, mute, effects, soundboard, recording (all sensitive except view lyrics and setlist navigation where stated).
The Live panel lists current grants and can add them explicitly.
