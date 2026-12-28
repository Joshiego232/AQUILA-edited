# AQUILA Studio Expansion — work checklist

Branch: `feature/aquila-studio-expansion`, starting from AQUILA 28.1 (`636c3980`).

Order of work: **Memory**, **Remote**, **Release**, **Vocal Studio**, **Live**. Each milestone has its own commits,
`./prova.sh all` green, and a line `MILESTONE <name>: done, commit <hash>` below.

## Milestones

- Memory: done (`77a3955c`), `./prova.sh all` green.
- Remote: done (`9a3ce9a1`), pairing QR code drawn and layout overlap mended in Task 6.
- Release: done (`fba399f9` + cleanup commit), layout aligned in Task 6.
- Vocal Studio: done (`39a2178d`), panel docs updated to match the 9 real tabs in Task 7.
- Live: done (`62c1fe4a` + follow-up commit adding `Sends…`, Feedback bus selector, `audio_rec` guard, Hold release in `mouse_up`, and mute redraw).

MILESTONE memory: done, commit 77a3955c
MILESTONE remote: done, commit 9a3ce9a1
MILESTONE release: done, commit fba399f9
MILESTONE vocal-studio: done, commit 39a2178d
MILESTONE live: done, commit 62c1fe4a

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

## Release — what was built

- New crate `crates/os-release` (GPL-3.0-or-later header; only dependency `sha2`, already used by the project):
  - `analysis.rs`: offline BS.1770/R128-principled measurements (K-weighting biquads, 400 ms blocks with 75 % overlap,
    absolute -70 LUFS and relative -10 LU gates, LRA 10–95 %, 4x oversampled true peak, sample peak, RMS, crest, DC,
    stereo correlation/balance, mono loss, clipping count/timestamps, leading/trailing silence, sample rate, bit
    depth, seven-band frequency distribution, warnings with timestamps) and a WAV reader (PCM 16/24/32, float 32/64).
    5 tests with synthetic signals.
  - `preview.rs`: streaming loudness/ceiling profiles marked as estimates, non-destructive gain/ceiling estimate,
    mono/small-speaker processing, codec availability note. 2 tests.
  - `metadata.rs`: all 22 release fields, validation (title/artist required, ISRC shape, UPC/EAN check digit, BPM,
    date), JSON/CSV/text export. 2 tests.
  - `lyrics.rs`: line/word timing document, offset, current line; TXT/LRC/Enhanced LRC/SRT/WebVTT/TTML export and
    import; validation for overlaps/invalid durations/missing lyrics. 3 tests.
  - `artwork.rs`: PNG/JPEG header inspection (resolution, aspect, color space, bit depth), warnings, recommended square
    export sizes, centre square crop and bilinear resize, and a pure-Rust baseline JPEG encoder with quality scaling.
    2 tests.
  - `deliverables.rs`: 11 deliverable presets with format/rate/depth/dither (no clean version: no censor regions),
    8 track/bus roles, filename template sanitizer, recipe selection validation. 1 test.
  - `package.rs`: `Artist - Title/` layout with Masters/Instrumental/Acapella/Performance/Stems/Artwork/Lyrics/Metadata/
    Reports/Checksums, SHA-256 checksums, QC report, safe non-overwriting writes and a stored ZIP writer. 2 tests.
- `crates/os-app/src/release.rs` + `views/release.rs`: Release workspace panel with eight tabs and actions (Read from
  project, Analyse song or picked file, streaming profile/original-normalized/mono/small speaker, deliverable rendering
  queue with cancel and role cycling, inline metadata editing with undo, artwork picker with size/quality and PNG/JPEG
  export, metadata export JSON/CSV/TXT, lyrics validate and export in six formats, chosen package destination and
  package writing). 8 app tests.
- Wiring: `Action::Release`, `State.release`, `mod release`, views paint, menu `TOOLS ▸ Memory ▸ Release...`.
- `docs/features/release.md` is the user page.

## Release — mending against `TASKS.md` step 3

- `Analyse song` renders the open song as the export does (clone of the project, 48 kHz 24-bit stereo, on the audio
  thread) and measures that file on a worker; `Choose file...` measures a picked WAV instead. Nothing is read or
  measured on the interface thread.
- Deliverables render from the open song through the existing export path (`export.rs`, `pattern_render::job`):
  distribution, high-res, CD, instrumental, acapella, explicit, performance, TV mix, role stems, individual tracks and
  preview snippets, with a queue, progress and cancel. Track roles default from names and can be cycled in the panel.
  The project is cloned per task; tests compare the project before and after rendering and after cancel.
- `Build release package` writes only files Release rendered from the song into the package (never raw channel
  samples), on a worker. The destination is chosen by the user; an existing package folder is never overwritten (a
  numbered name is used).
- Release date starts empty.
- Artwork is chosen with the file dialog, read on a worker, centre-cropped to a square, resized to 3000/2048/1400/1024/600
  and exported as PNG or baseline JPEG with adjustable quality, on a worker.
- `AddTrackByRole` and the clean-version deliverable are gone: no control without an effect remains. A quality label is a
  label, not a button.
- Metadata: all 22 fields and the explicit flag are edited inline; each change is one undo step stored in the project
  info (`ProjectInfo.release_metadata`, Lemon chunk `MLRM`), saved with the song.
- Streaming preview: the engine applies normalized gain/ceiling, mono fold-down and small-speaker filtering to live
  playback through `os_engine::release_preview`; exports ignore the switch and the master is never changed.

## Release — known gaps / notes

- Clean versions are not offered: user-defined censor regions do not exist in this build.
- Custom export recipes beyond the default filename template are not saved by the user; sample-rate conversion and
  dither follow each deliverable preset.
- Codec preview is a note only when an encoder such as ffmpeg is present; no fake encoding. Embedded metadata in audio
  containers and the optional lyric video export are not included.
- Lyrics editing (tap-to-sync, timing handles, syllable sync, background vocalists/translations editors, import dialogs)
  reuses the karaoke editor; the Release panel shows the lines and exports/validates them.
- Panel texts of Release are not yet all in `language_production.tsv` / `language_russian.tsv` (`TASKS.md` step 6), and
  the final report (`TASKS.md` step 7) is pending.
- Package ZIP is stored (uncompressed) but standard-compliant. Package Artwork holds the original chosen file; the
  cropped/exported PNG and JPEG are written under the project's Releases/Artwork folder.
- No distributor acceptance or certified-compliance claim is made.

## For HANDOFF.md / README (not edited here)

- Release is TOOLS ▸ Release... with eight sections; analysis follows BS.1770/R128 principles as estimates; deliverables
  render from the song; packages go to a chosen folder with QC report, SHA-256 checksums and ZIP. New crate
  `os-release` is first-party GPL-3.0-or-later; no new third-party assets, so `CREDITS.md` needs no entry for Release.

## Vocal Studio — what was built

- New crate `crates/os-vocal` (first-party, GPL-3.0-or-later, no dependencies): `pitch_contour` (autocorrelation),
  `analyze_take` (pitch stability without penalising vibrato, timing, clipping, noise floor, SNR, activity, phrase
  completeness, discontinuities), `Weights` + `score_take` explanations, `suggest_comp` (alternatives, locks, manual
  overrides), `detect_breaths` + `breath_gain_envelope` (smooth attack/release), `detect_clicks` + `repair_clicks`
  (second-difference detector, preview-only interpolation, max duration), `auto_gain_curve` (target, boost/reduction
  clamp, noise/silence protection, smoothing), `harmony_intervals` (scale-aware) and `chord_tones`, 5 `DOUBLER_PRESETS`,
  `detect_sibilance`, heuristic `diagnostics` (clipping, noise, low level, plosives, sibilance, handling noise,
  dropouts), 14 `RECORDING_PRESETS`, `phrase_window` and `take_label`. 9 unit tests.
- `crates/os-app/src/vocal_studio.rs` + `views/vocal_studio.rs`: 11-section workspace (Workspace, Smart Comp, Breath,
  De-click, Auto Gain, Harmony, Doubler, Sibilance, Diagnostics, Presets, Lyrics) with WAV analysis, preset selection,
  harmony/doubler selection, detectors, gain-curve graph, accept/reject/lock, phrase teleprompter. 1 app test.
  Renamed from `vocal` to avoid collision with the existing tuning `crate::vocal` module; the existing module, views and
  shortcuts are untouched.
- Wiring: `Action::VocalStudio`, `State.vocal_studio`, menu `TOOLS ▸ Memory ▸ Vocal Studio...`, views paint. Menu group
  indices updated for the three added TOOLS items.
- `docs/features/vocal-studio.md` is the user page.

## Vocal Studio — known gaps / notes

- The workspace displays analysis and detects regions/envelopes; drawing envelopes onto the existing take lanes/comp
  clips, audition playback, add/remove gain points, crossfade editing, actual harmony voice rendering to tracks, the
  doubler audio processor, frequency-range de-esser controls, and applying repair/breath/envelope results through
  project history need wiring into the existing clip/comp/tuning engine. The helpers and presets are real and tested.
- Recording presets are parameter sets; a one-click apply to the live recording chain is not wired.
- Smart Comp scores one WAV take at a time from the project folder (take-lane selection per phrase is presented as
  helper data; the full phrase grid UI reuses existing comping infrastructure in later work).
- Teleprompter reads shared project lyrics; punch-in, repeat-phrase recording and automatic take labelling require
  transport/recording hookups beyond this build.
- No medical or vocal-health diagnosis is made; diagnostics are labelled heuristic.

## Live — what was built

- New crate `crates/os-live` (first-party, GPL-3.0-or-later, no dependencies): `Setlist`/`Song` (save/load versioned
  `AQUILA-SETLIST 1`, reorder, duplicate, duration, remaining time, missing asset checks), `MicMixer`/`MicChannel`
  (4+ channels, input, digital trim separate from preamp, meters/peak hold, mute/solo/pan, HP, gate, denoise, EQ,
  compressor, de-esser, pitch key/scale, sends, output, monitor, arm, preset, digital-sum warning), `LatencyPlan`
  (reported vs estimated latency, plugin bypass, lightweight recovery, overload warning), `FeedbackManager`
  (narrowband ratio detection, max 4 adaptive notches, max 9 dB, manual notches, bypass, reset),
  `Soundboard`/`Pad` (banks of 16, modes one-shot/hold/toggle/loop, file/volume/fade/shortcut/MIDI/output, preload plan),
  `LyricView` (previous/current/next, font, contrast, auto-scroll, mirror, audience, external display), `RecordingPlan`
  (sources, bytes/sec, storage remaining, warnings, recoverable partial files, session naming), `Emergency` (save once
  and restore with ramps), `RemoteGrants`/`LivePermission` (explicit permissions, sensitive classification), `show_time`
  and pad shortcuts. 9 unit tests.
- `crates/os-app/src/live.rs` + `views/live.rs`: full-screen toggle, large transport, emergency row, status/mixer/
  feedback/lightweight recovery, lyrics teleprompter, 16+ soundboard pads, recording session, remote grant controls,
  setlist save/load. 1 app test.
- Wiring: `Action::Live`, `State.live`, menu `TOOLS ▸ Memory ▸ Live...`, views paint. `docs/features/live.md`.

## Live — known gaps / notes

- Live is a performance control surface and state/DSP helper layer; real multi-input device capture, per-channel DSP
  audio graph, click routing to headphones, separate audience outputs, backing/stem playback with tempo/key changes and
  loops, feedback notches applied to actual buses, soundboard file playback, multitrack disk writing, post-performance
  project creation and external display windows are not yet connected to the audio engine in this build. Routing must
  stay on the existing engine.
- Pad file assignment, microphone preset selection and typing setlist edits happen from project/device setup or future
  UI; the panel supports triggering and status. Lyrics are read from the current song/project.
- Remote integration defines permissions and grants in Live state; the existing `remote_web` HTTP server does not yet
  dispatch Live actions. Sensitive controls require explicit grants.
- Latency values are configuration estimates and device-reported figures where available; no zero-latency claim.
- Emergency ramps are defined (`ramp_frames`, 10 ms) and state transitions are safe; the audio callback's gain ramp
  uses the existing smoothing infrastructure when wired.

## For HANDOFF.md / README (not edited here)

- Vocal Studio is TOOLS ▸ Vocal Studio with 11 sections; Live is TOOLS ▸ Live with full-screen performance controls.
  New crates `os-vocal` and `os-live` are first-party GPL-3.0-or-later; no third-party assets, so `CREDITS.md` needs
  no change. Document the new menu entries and feature pages.

## Final report (28 December 2026)

### What works and was tested

- **Memory** (`77a3955c`, `289468ba`): preallocated circular RAM buffer for audio input and MIDI, opt-in via
  **TOOLS ▸ Memory...** (`Shift+R`), zero background device polling while off, recovers to normal audio clips/pattern
  notes in one undo step.
- **Remote** (`9a3ce9a1`, Task 6 fix): local-network HTTP server (off by default), single-use 5-minute pairing code,
  global wrong-code lockout/rotation, owner confirmation, CSPRNG tokens (`getrandom`), strict `Host`/`Origin` checks,
  bounded per-connection workers, QR code in the desktop panel (overlapping pairing-code text and card height fixed and
  re-verified by screenshot), session-scoped Live mode.
- **Release** (`581b21a1`, `01a0588f`, `14f5d37b`, `fba399f9`): renders the open song (or a picked WAV) on a worker for
  analysis, renders selected deliverables through the existing export pipeline, applies streaming preview gain/ceiling,
  mono, and small-speaker filters on live playback only, saves all 22 metadata fields + explicit flag in the `MLRM`
  chunk with undo, centre-crops/resizes artwork to PNG/JPEG on a worker, and writes non-overwriting packages with
  SHA-256 checksums, QC report, and stored ZIP using only Release-rendered files.
- **Vocal Studio** (`39a2178d`): 9-tab workspace acting on the selected unlocked forward audio clip on a worker thread
  — Smart Comp over aligned take lanes, Breath/Sibilance/Auto Gain as editable clip gain regions, De-click to a new WAV
  beside the original, fixed-interval Harmony (`whole_formant`, formants preserved) to new tracks, heuristic
  diagnostics, and 14 recording presets that append real effect chains in one undo step.
- **Live** (`62c1fe4a` + Task 5 follow-up): mixer-track microphone control (`Input…`, `Output…`, `Sends…`, arm,
  point, monitor, mute, solo, FX bypass, trim, pan, level, 8 vocal effects + wet mix, multitrack recording counting real
  `.wav` files on disk), background setlist backing WAV loading (missing files leave playing audio untouched), 16
  soundboard pads (One shot, Hold released on `mouse_up`, Toggle, Loop, output routing), 5 ms emergency gain ramps in
  `os_engine::live_safety` (verified on rendered engine audio), manual feedback cuts (max 3 narrow `ML EQ` bells per
  insert, refused while recording, bus selector in the Feedback tab), lyrics display, and permission-checked Remote Live
  control.
- **Translations & screenshots (Task 6)**: all 5 panels rendered in Studio skin at `1440x900` and `1024x640`; Remote
  pairing-card overlap, Release deliverable column width, and Memory status-line clip width fixed and re-checked. Added
  220 entries to `language_production.tsv` (FR/ES/DE/PT-BR/IT/KO/JA/ZH-CN) and 241 to `language_russian.tsv` (RU).
- **Test run on final state**: `./prova.sh all` -> **2,914 passed, 0 failed** (of 3,064, 150 ignored), in 197 s.
  Earlier crate runs at `62c1fe4a` passed `os-engine` (530), `os-session` (251), `os-remote` (10).

### What is not included or not tested

- **Live:** four real hardware microphones simultaneously on a live interface; separate physical audience/performer
  stage outputs and acoustic feedback with speakers; real mobile control over Wi-Fi; automatic howl detection on Live
  mixer inserts (only in karaoke's `os_session::live_voice`); full `.lmn` project switching/stems/click tracks/auto
  transitions in setlists; pad bank 2 UI and per-pad volume/MIDI/color editing; Live teleprompter mirror/font/external
  display; Remote unmute/restore.
- **Vocal Studio:** Doubler and Lyrics teleprompter tabs (removed until wired); weight sliders/phrase lock UI/custom
  crossfade editors in Smart Comp; harmony following a chord track or MIDI.
- **Remote:** TLS/HTTPS (trusted-LAN HTTP only); live input meter/peak/clipping/monitor/punch_out/take values in the
  snapshot (currently baseline defaults).
- **Release:** clean versions (no user-defined censor regions); lyric video export; embedded audio container metadata.
- **Merge note (before merging into `codice/`):** this branch started at `636c3980`, before `codice/` moved built-in
  CLAP IDs to `com.aquila.studio.*` (HANDOFF §60). Reconcile any old built-in IDs and ML Plasma bundle during merge.

## Memory mending — microphone stream

- Memory now opens the selected input with `crate::capture::open_input` in the app tick (`memory::tick_app`) while Memory
  is on, even when no track is armed. The stream is kept in `App.memory_mic` (`MemoryMic`), not in model state.
- The stream closes when Memory is turned off (immediate), when the device goes (stored device missing or no longer in
  the device list), when a track/input monitor already uses that input (Memory does not open a second stream), and at
  exit (`memory::shutdown_app`). A track that starts on the same input takes Memory's stream (`memory::take_stream`).
- The Memory panel shows the open/shared/error status line, and the main window hint bar appends the microphone status
  when open.
- Added test `memory::tests::memory_opens_the_input_with_no_track_armed_and_closes_it` covering open with no armed
  track, no second open on the next tick, busy/track case, device gone, on/off toggle, device change and exit.
- `stage.rs` was not changed.

## AQUILA Remote — security mending

- Pairing (`crates/os-remote/src/lib.rs`): `/api/pair` now rotates the code on every use and on every fifth wrong code
  (counted globally, with waits 30/60/120/240/300 s, HTTP 429 during a wait). A correct code creates a pending request
  (HTTP 202) and no session; the device polls `GET /api/pair/status?id=` and gets a token once after
  `RemoteServer::confirm_device`. `deny_device` refuses it (HTTP 403). `pending_devices()` feeds the panel. New
  sessions get `DEFAULT_PERMISSIONS = ["transport","lyrics"]`; `/api/command` checks `required_permission` against the
  session's permissions, and the panel can add Record/Mixer/Vocals with `set_permission`.
- Random values: `random_hex` uses `getrandom::fill` (crate already in `Cargo.lock`); the time fallback is removed.
  `random_hex`/`fresh_code` return `Result`; `start()` fails when the OS random source is unavailable.
- `/api/state` returns only the published state JSON; `pair_code` is not included.
- Connections: `accept_loop` spawns one worker thread per accepted socket behind a 32-connection `AtomicUsize` limit
  (`SlotGuard`). `handle` enforces a 5 s total deadline (408), 64 KiB whole-request limit (413), 16 KiB body limit
  (413, refused from headers) and 100 ms read slices.
- Host/Origin: `authorize_host` parses host and port exactly; with a wildcard bind it accepts only `localhost`, loopback
  and the computer's own interface IPs (`local_addresses` via `getifaddrs` per `[target.'cfg(unix)'.dependencies]
  libc`, plus routing probes; loopback fallback on other systems), and requires the exact server port. Suffix matches
  are rejected.
- Desktop/app: `WebUi.pending`, `WebAct::ConfirmPending/DenyPending`, a **Waiting for confirmation** section with
  Confirm/Deny in `views/remote.rs`, and the embedded page polls the status endpoint while waiting.
- Tests: `os-remote` has 8 tests, including `pairing_needs_desktop_confirmation_defaults_to_transport_and_lyrics_and_hides_pair_code`,
  `pairing_wrong_codes_rotate_after_five_and_wait_longer_globally`, `random_tokens_come_from_the_os_source_only`,
  `wildcard_bind_accepts_only_localhost_and_local_interface_addresses`,
  `connections_have_workers_size_limit_and_total_time_limit`, plus updated allowlist/rate/asset tests. `os-app` adds
  `remote_web::tests::pending_device_waits_for_owner_and_starts_with_transport_and_lyrics`.
- Docs: `docs/features/remote.md` updated for confirmation, limits, random source, host checks and permissions.
