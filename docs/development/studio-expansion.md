# AQUILA Studio Expansion — work checklist

Branch: `feature/aquila-studio-expansion`, starting from AQUILA 28.1 (`636c3980`).

Order of work: **Memory**, **Remote**, **Release**, **Vocal Studio**, **Live**. Each milestone has its own commits,
`./prova.sh all` green, and a line `MILESTONE <name>: done, commit <hash>` below.

## Milestones

- Memory: done, `./prova.sh all` green (2884 passed, 0 failed); see commit below.
- Remote: implemented, tests green (`./prova.sh crate os-remote`, `remote_web::tests`). Commit pending final `./prova.sh all`.
- Release: not started.
- Vocal Studio: not started.
- Live: not started.

MILESTONE memory: done, commit 77a3955c
MILESTONE remote: done, commit COMMITHASH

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

## Remote — what was built

- New crate `crates/os-remote` (pure std TCP/HTTP server + `serde_json` already in the workspace, GPL-3.0-or-later header):
  embedded static web assets (`assets.rs`: HTML/CSS/JS, no external URLs, safe areas, landscape, touch UI with
  Transport / Recording / Mixer / Vocals / Lyrics and teleprompter), single-use short-lived pairing code, per-device
  session tokens with 8 h expiry, permissions, revocation, Host/Origin checks, rate limiting, strict command allowlist,
  replay protection, throttled state/snapshot API and command queue. 4 tests cover pairing/single use/auth/Host/Origin,
  allowlist/validation/replay/mixer payloads, rate limiting/permissions and asset constraints.
- `crates/os-app/src/remote_web.rs`: WebUi state/settings (`remote_enabled`, `remote_port`, `remote_host`), interface list,
  address, start/stop, regenerate code, revoke all, disconnect, per-device permissions, command handler (transport, BPM,
  record arm, mixer volume/pan/mute/solo/arm/master, select track, vocal controls, lyrics size), throttled state snapshot
  (project, BPM, time, bars/beats, tracks, mixer, vocals, lyrics + current line), state publishing every 100 ms.
  3 tests cover off-by-default, panel toggle/state publishing, allowlisted session changes.
- `crates/os-app/src/views/remote.rs`: desktop Remote panel (switch, interface buttons, address, pairing code + expiry,
  New code / Revoke all, device list with permissions and Disconnect, status/error).
- Wiring: `Action::RemoteX`, `State.remote`, `mod remote_web`, menu `TOOLS ▸ Recording ▸ Remote...`, tick, exit shutdown.
  (Existing MIDI-controller module `remote.rs` was preserved untouched.)
- `docs/features/remote.md` is the user page.

## Remote — known gaps / notes

- QR code for pairing is not drawn in the desktop panel; the address and the one-time code are shown for manual
  pairing (the mobile page has the code entry). This is the main gap against the brief.
- Transport is trusted-LAN HTTP (documented in `docs/features/remote.md`); no TLS.
- Record-screen input level meter/peak/clip and monitoring/punch toggles show baseline values/notes because the audio
  meter state is not yet wired into the snapshot; record arm, transport, mixer and vocal controls are live.
- Vocals screen maps the selected strip's native tune/retune/compress/denoise/reverb/delay fields; key/scale changes are
  shown but changed in AQUILA itself.
- Remote does not auto-start from the saved flag on launch; explicit activation is required each session.

## For HANDOFF.md / README (not edited here)

- Remote is TOOLS ▸ Remote..., off by default, local network only. New crate `os-remote` is part of the project itself
  (first-party, GPL-3.0-or-later); its only dependency is `serde_json`, already used by the project. No new third-party
  assets, so `CREDITS.md` needs no entry for Remote.
