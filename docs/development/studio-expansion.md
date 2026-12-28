# AQUILA Studio Expansion — work checklist

Branch: `feature/aquila-studio-expansion`, starting from AQUILA 28.1 (`636c3980`).

Order of work: **Memory**, **Remote**, **Release**, **Vocal Studio**, **Live**. Each milestone has its own commits,
`./prova.sh all` green, and a line `MILESTONE <name>: done, commit <hash>` below.

## Milestones

- Memory: done, `./prova.sh all` green (2884 passed, 0 failed); see commit below.
- Remote: not started.
- Release: not started.
- Vocal Studio: not started.
- Live: not started.

MILESTONE memory: done, commit COMMITHASH

## Memory — what was built

- New crate `crates/os-memory` (pure `std`, no third-party dependencies, GPL-3.0-or-later header): preallocated circular
  audio history (15/30/60/120/300 s, default 120 s), 32-bit float samples in atomic words, optimistic lock-free snapshot
  with lap detection, `peaks_fast` waveform preview, and `MidiHistory` (notes, velocity, bend, CC including CC 64,
  aftertouch, per-channel MPE, wall time + song tick, boundary-crossing notes clipped, held notes closed).
  12 unit tests cover wrapping, sample-rate changes, concurrent snapshot while pushing, MIDI boundaries, empty buffer,
  long sessions, memory estimate.
- `crates/os-session/src/capture.rs` `push_inputs_at` pushes selected input channels into the ring from the audio
  callback via `os_session::memory_push`; the callback never locks, allocates, or copies the history.
- `crates/os-app/src/memory.rs`: opt-in settings (`memory_enabled`, `memory_seconds`, `memory_device`, `memory_channels`),
  input device/channel selection, memory estimate, MIDI hooks, preview refresh, Shift+R, recovery of audio to a normal
  WAV + audio clip (new or selected track, original position or playhead, trim silence) and of MIDI to pattern notes,
  single-step undo/redo (`Recovered from Memory` / `Recovered MIDI from Memory`), audition, clear on off/song change/exit.
  Tests: off by default and settings choices, song-change clearing, MIDI recovery single undo/redo, panel open/close and
  actions, audio recovery WAV clip with one undo/redo.
- `crates/os-app/src/views/memory.rs`: Memory panel (switch + memory estimate, duration, input device and channel buttons,
  waveform with selection handles, MIDI note preview, new/selected track, original position, trim silence, 15 s/30 s/1 min/
  All/Selection, MIDI to pattern, Audition, Clear).
- Wiring: `crates/os-app/src/app.rs` (`Action::Memory`, `State::memory`, `Drag::MemoryHandle`, tick, Shift+R, menu
  handler, mouse drag), `views/mod.rs`, `views/menus.rs` (TOOLS ▸ Memory...), `record.rs` (MIDI note on/off hooks),
  `midi_play.rs` (CC/bend/pressure/MPE hooks), `shell.rs` (clear on exit), `crates/os-app/src/lib.rs`.
- `docs/features/memory.md` is the user page.

## Memory — known gaps / notes

- `crates/os-app/src/audio_log_ui.rs` is an unwired stale duplicate of the existing Retro audio capture panel
  (`audio_log.rs` is the wired one). It was not touched.
- Advanced Memory items from the brief that are minimal in this first cut: silence threshold is fixed (about -60 dBFS)
  rather than exposed as a setting; transient-based selection helpers are not included; recovered take names are
  automatic (`Memory_<timestamp>.wav`) with timestamp in the name.

## For HANDOFF.md / README (not edited here)

- Memory is opt-in via TOOLS ▸ Memory... (Shift+R), keeps audio input and MIDI in RAM for 15/30/60/120/300 s (default
  120 s), and recovers to normal clips/pattern notes with one undo. No third-party material was added, so `CREDITS.md`
  needs no entry for Memory.
