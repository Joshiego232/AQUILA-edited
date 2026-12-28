# AQUILA Memory

Memory keeps the last few minutes of your audio input and MIDI performance in RAM so you can recover an idea you played
before pressing Record. It is off by default.

## Opening the panel

Open **TOOLS ▸ Memory...** or press **Shift+R**. The panel shows the capture switch, the duration and the input choice, a
waveform of the remembered audio, a preview of the remembered MIDI notes, selection handles, and the recovery buttons.

## What is captured

- Audio from the selected input device, with the input channels you tick (mono, stereo or several channels), at the
  device's sample rate, in 32-bit floating-point precision.
- A fixed circular history of 15, 30, 60, 120 or 300 seconds. The default is 120 seconds. The buffer is preallocated when
  capture is turned on; the audio callback writes into it without locking or allocating, and a snapshot can be taken while
  capture continues.
- The last 15, 30, 60, 120 or 300 seconds of input are shown with the memory estimate before you turn capture on.
- MIDI from all inputs: note on/off, velocity, pitch bend, sustain pedal (CC 64), control changes, channel and poly
  aftertouch, and MPE expression where the device supports it. Every event keeps both its wall time and its song position,
  so tempo changes, loops, stops and recording starts do not lose the performance. Notes that cross the buffer boundary or
  are still held at the end are closed cleanly, so recovery never leaves stuck notes.

## Privacy and control

- Capture is disabled by default and only starts when you press **Capturing: off** in the panel.
- A red dot beside the switch shows that capture is active.
- **Clear** drops the remembered audio and MIDI immediately.
- Turning Memory off, changing song, and closing the program all clear the history.
- Nothing is written to disk until you recover a selection. No microphone is activated unless capture is on.

## Recovering a performance

Drag the two handles over the waveform to choose a range, or use one of the buttons:

- **15 s**, **30 s**, **1 min**, **All**: recover that part of the buffer.
- **Selection**: recover the part between the handles.
- **MIDI to pattern**: write the selected MIDI as normal pattern notes.
- **Audition**: play the selected range.

Options:

- **New track** creates an audio track with its own mixer insert; **Selected track** places the clip on the current track.
- **Original position** puts the clip where it was played in the song (when the song was playing); otherwise it goes at the
  playhead.
- **Trim silence** removes leading and trailing silence (below about -60 dBFS).

Recovered audio is written as a normal WAV file named `Memory_<timestamp>.wav` in the project's Recorded folder and
placed as an ordinary audio clip; recovered MIDI becomes ordinary pattern notes. One **Undo** (Ctrl+Z) takes the whole
recovery back, and **Redo** puts it back. A quiet performance or an empty buffer gives a clear message instead of creating
a clip. Automatic take names carry the date and time so several ideas kept in one session stay apart.

## Limitations and troubleshooting

- Memory holds input audio, not the program's output. Select the device and channels you want in the Input row.
- The estimate grows with sample rate, channels and duration: a stereo input for 5 minutes at 96 kHz is the largest
  choice. If the computer cannot allocate the buffer, Memory stays off and says so; choose a shorter duration or fewer
  channels.
- MIDI notes from a device must reach the program (MIDI input enabled for that device) to be remembered.
- Memory is per session. Closing the program clears it, so recover before quitting.
