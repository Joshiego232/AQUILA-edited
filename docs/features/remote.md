# AQUILA Remote

AQUILA Remote lets a phone, tablet or another computer on the same local network control the running AQUILA session —
made for a vocalist inside a booth who needs transport, recording and their lyrics without going back to the desk.

## Turning it on

1. Connect the phone or tablet to the same local network as the computer.
2. Open **TOOLS ▸ Remote...** in AQUILA.
3. Choose the local network interface (the loopback address is only for the same computer).
4. Press **Remote: off** to turn it on. The panel shows the address, a QR code, and a six-digit pairing code.

Remote is **off by default**. No port is opened until you turn it on.

## Pairing a device

Open the address shown in the panel in Safari (iPhone/iPad) or Chrome (Android or desktop), type the six-digit code and a
name for the device, and press **Connect**. The code works once and expires after five minutes. For another device press
**New code**; the old code stops working.

After the code is accepted, the device waits: the desktop panel shows it under **Waiting for confirmation** with
**Confirm** and **Deny** buttons. A device gets no session until the owner presses **Confirm**.

Five wrong codes make a new code at once, for all clients together, and start a wait that grows with each rotation
(30, 60, 120, 240, then 300 seconds). During the wait even the correct code is refused.

Every confirmed device gets its own session (eight hours) and starts with Transport and Lyrics only. The panel lists
connected devices with permissions for Transport, Record, Mixer, Vocals and Lyrics; the owner can allow Record, Mixer
and Vocals in the panel, and commands outside the granted permissions are refused. Use **Disconnect** for one device
or **Revoke all** to disconnect every device and make a new code. **New code** keeps connected devices and changes the
code for the next one.

## The screens

- **Transport:** Play, Pause, Stop, Record, Return to beginning, previous/next marker, Loop, Count-in, Metronome, tempo
  setting, current time, bars and beats, BPM and the project name. State updates automatically and reconnects if the
  connection drops.
- **Recording:** a large Record button, armed track selector, input monitoring/punch controls, and take actions. Input
  level (`level`), peak dB (`peak_db`), clipping (`clipping`), `monitor`, `punch_out`, and take label (`take`) are not
  yet wired from the live audio engine in the snapshot (they report default values `0.0`, `-60.0`, `false`, `"--"`).
- **Live:** when **TOOLS ▸ Live...** is open, Remote switches to Live mode. Normal grants cannot operate Live; each
  device starts with no `live.*` grants until the owner toggles them in the Live panel's **Remote** tab. Leaving Live
  clears all `live.*` grants and queued commands.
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
- Pairing needs the short-lived, single-use code, a global five-wrong-code limit with code rotation and growing waits,
  and desktop confirmation for every new device. Sessions are random tokens from the OS random source (getrandom);
  without that source the server does not start. Unpaired requests are refused.
- Host and Origin headers are checked against `localhost` and the addresses of this computer's own interfaces only
  (exact host and port, no suffix match), which blocks DNS rebinding. Bursts are rate limited; commands must be on a
  strict allowlist, need the device permission granted in the panel, and invalid, unknown or replayed command ids are
  rejected. Destructive commands are never repeated.
- Each connection has its own worker with limits on the number of connections (32), request size (64 KiB, body 16 KiB)
  and total request time (5 seconds), so one slow client cannot block the others.
- `/api/state` does not contain the pairing code. New devices get Transport and Lyrics; Record, Mixer and Vocals need
  the owner's permission in the panel.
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
