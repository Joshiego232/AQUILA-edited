# AQUILA Remote

AQUILA Remote lets a phone, tablet or another computer on the same local network control the running AQUILA session —
made for a vocalist inside a booth who needs transport, recording and their lyrics without going back to the desk.

## Turning it on

1. Connect the phone or tablet to the same local network as the computer.
2. Open **TOOLS ▸ Remote...** in AQUILA.
3. Choose the local network interface (the loopback address is only for the same computer).
4. Press **Remote: off** to turn it on. The panel shows the address and a six-digit pairing code.

Remote is **off by default**. No port is opened until you turn it on.

## Pairing a device

Open the address shown in the panel in Safari (iPhone/iPad) or Chrome (Android or desktop), type the six-digit code and a
name for the device, and press **Connect**. The code works once and expires after five minutes. For another device press
**New code**; the old code stops working.

Every paired device gets its own session (eight hours). The panel lists connected devices with permissions for
Transport, Record, Mixer, Vocals and Lyrics. Use **Disconnect** for one device or **Revoke all** to disconnect every
device and make a new code. **New code** keeps connected devices and changes the code for the next one.

## The screens

- **Transport:** Play, Pause, Stop, Record, Return to beginning, previous/next marker, Loop, Count-in, Metronome, tempo
  setting, current time, bars and beats, BPM and the project name. State updates automatically and reconnects if the
  connection drops.
- **Recording:** a large Record button, armed track selector, input meter with peak and clipping, input monitoring,
  take number, keep take, record again (previous takes stay unless you undo them), undo last take, pre-roll and
  punch in/out controls.
- **Mixer:** channel strips with volume, pan, mute, solo, record arm, selection and master level; metering and state stay
  in sync with the desktop.
- **Vocals:** the native vocal controls that exist on the selected strip: pitch correction, key and scale information,
  retune speed, humanization, reverb, delay, compression and denoise.
- **Lyrics:** synchronized scrolling lines, current line highlight, next line preview, adjustable text size, manual
  scrolling, full-screen teleprompter, and playback synchronization.

The interface is touch-first and responsive, works in portrait and landscape, respects device safe areas, and is served
completely from inside AQUILA (no external fonts, scripts, images or internet access are needed).

## Security and network scope

- The server binds only to the local interface you choose. It is never exposed to the public internet.
- Pairing needs the short-lived, single-use code. Sessions are random tokens; unpaired requests are refused.
- Host and Origin headers are checked against the address; bursts are rate limited; commands must be on a strict
  allowlist and invalid, unknown or replayed command ids are rejected. Destructive commands are never repeated.
- No filesystem access, shell commands, plugin loading or operating-system control is exposed.
- **Transport is HTTP on the local network (trusted-LAN only).** Browsers do not accept a self-signed certificate for
  this pairing page without warnings, so use Remote only on a trusted home/studio network you control, and turn it off
  when not needed.

## Troubleshooting

- **The phone cannot open the address:** make sure both devices are on the same network (not guest Wi-Fi isolation) and
  that the computer firewall allows AQUILA's local port. Try the other interface listed in the panel.
- **The pairing code is refused:** codes are single use and expire after five minutes; press **New code**.
- **A control does not respond:** each screen only exposes controls that exist on the current strip; check that the
  device has that permission in the panel.
- **Connection drops:** the page reconnects by itself; if the session was revoked or expired, pair again.
