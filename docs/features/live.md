# AQUILA Live

Open **TOOLS ▸ Live...** for a performance interface with large, high-contrast buttons and a full-screen toggle. Live
routes its controls through AQUILA's existing mixer, recorder, and audio engine; it never claims zero latency or
guaranteed feedback prevention.

## Emergency controls

Four buttons stay at the top of the panel: **Mute microphones**, **Mute backing**, **Mute master**, and **Restore**.
Each switch controls a shared gain stage inside the audio engine (`os_engine::live_safety`) with a smooth 5 ms ramp
(well under 10 ms at 48 kHz), separate from project faders, sends, and automation:

- **Mute microphones** fades monitored hardware inputs before they enter the mixer inserts; recording still captures the
  dry input signal.
- **Mute backing** fades backing pads, clips, and instruments before monitored microphones are mixed into the same
  buses.
- **Mute master** fades the main output and any configured extra hardware outputs.
- **Restore** clears all three mutes and ramps the audio back up smoothly.

## Setlist & pads

- **Add song…** picks a WAV backing track and appends it to the setlist; **Save setlist** and **Load setlist** read and
  write `Setlists/live.aqlset` in the project data folder (`AQUILA-SETLIST 1`).
- **Previous**, **Start**, and **Next** decode the selected song's backing WAV on a background thread (files up to
  256 MiB) and start it on the audio engine (`Main` output). A missing or unreadable file reports an error and leaves the
  currently playing backing track untouched.
- Sixteen soundboard pads (bank 1) let you assign a WAV file (**Pad N · File…**), choose a trigger mode (**One shot**,
  **Hold**, **Toggle**, or **Loop**), and route the pad to **Main** or a mixer insert (`Mixer · N`). **Hold** releases
  when the mouse button is released; **Toggle** and **Loop** stop cleanly with a 3 ms fade when triggered again. **Stop**
  stops the backing track; **Stop all** fades out backing and pads together.
- Not in this build: opening full `.lmn` project files from a setlist, multitrack backing stems, click-track routing,
  automatic setlist transitions, bank switching past 16 pads, per-pad volume/color/keyboard/MIDI editing, or live playing
  indicators on individual pad tiles.

## Microphones

Every mixer insert (`Bus 1` through the last insert) can be controlled four at a time with **‹** / **›**:

- **Input…**, **Output…**, and **Sends…** open the standard mixer routing popups.
- **Arm**, recording point (**Ext** / **Track**), monitoring mode, **Mute**, **Solo**, and **Effects** bypass act
  directly on that mixer insert.
- **Trim**, **Pan**, and **Level** adjust preamp trim, pan, and fader level with `−` / `+` buttons.
- Eight vocal processing toggles (**HP + EQ**, **Gate**, **Denoise**, **Compressor**, **De-esser**, **Tune**, **Reverb**,
  **Delay**) insert or bypass the matching built-in effect (`ML EQ` with an 85 Hz low cut, `ML Gate`, `ML Denoise`,
  `ML Limiter`, `ML De-Esser`, `ML Vocal Tune`, `ML Reverb`, `ML Delay`) with `−` / `+` wet-mix controls.
- **Record** arms AQUILA's standard multitrack recorder (requires at least one armed track with an input or mixer pickup,
  and Stack/Comp recording mode). **Stop** stops the transport. When writers finish, the status line reports
  `Recorded WAV files in project: N`, counting only distinct new `.wav` files that exist on disk.

## Feedback

Manual resonance cuts on any microphone insert: choose a frequency between 80 Hz and 10000 Hz (`−1000` to `+1000` Hz),
then press **Cut −6 dB** to insert a narrow `ML EQ` bell (0.1 octave wide, labeled `Live cut <Hz> Hz`). Limits: up to
3 cuts per insert, spaced at least `f / 12` apart, refused while recording. **Bypass cuts** / **Enable cuts** and
**Remove cuts** act only on Live cuts in one undo step, leaving other effects on the insert untouched.

Automatic howl detection runs only in Karaoke's `os_session::live_voice`, not yet on Live's mixer inserts.

## Lyrics

Displays the current setlist entry's lyrics (current line highlighted with the next two lines below) and **Previous
line** / **Next line** buttons. Mirrored teleprompter mode, font-size controls, automatic scrolling, and external
audience windows are not wired in the Live panel.

## Remote

When **TOOLS ▸ Remote...** has a running server and Live is open, Remote switches to session-scoped Live mode: all
`live.*` grants start off, normal transport grants cannot operate Live, and leaving Live clears every `live.*` grant and
queued command. The **Remote** tab lets you cycle paired devices and toggle **Lyrics**, **Setlist**, **Playback**,
**Mic levels**, **Mute** (`Mute microphones` only — Remote cannot restore mutes), **Effects**, **Pads**, and
**Recording** per session. Remote microphone controls address inserts 1–4 only when an input is assigned to that insert.

## What was not tested

- Four real hardware microphones recorded simultaneously on a live audio interface.
- Separate physical stage outputs (audience vs. performer mixes) and acoustic feedback behavior with live speakers.
- Real mobile phone/tablet control over Wi-Fi on a stage network.
- Automatic tests use synthetic engine audio and simulated capture buffers (`TEST_RECORDING`).
