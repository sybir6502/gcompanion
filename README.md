# gcompanion

**English** | [Polski](README.pl.md)

An app for a guitarist taking part in a recording session with
[recorder](https://github.com/sybir6502/recorder) on a local network. The guitar goes through
effects and on to the recorder (one track) and to the headphones. The mix of the rest of the
band comes back from the recorder. The app finds the recorder on the network by itself, no
addresses to type in.

The app's interface is in Polish; labels below are given in Polish with an English
translation.

## What's in the window

- **"Twoje imię" (Your name)**: how the recorder will label your track (defaults to the
  computer's name).
- **"Znalezione sesje" (Sessions found)**: projects of recorders running on the network.
  "Dołącz" (Join) sends the guitar to a free recorder input. The app remembers the project
  and joins it automatically on the next start. "Rozłącz" (Disconnect) stops sending.
- **Indicator light**: red "NAGRYWANIE" (RECORDING) while the engineer is recording, green
  "odtwarzanie" (playing) or "stop", with the song clock.
- **Effects**: wah-wah, octave fuzz, fuzz, boost, overdrive, distortion, chorus, flanger and
  delay.
  - The guitar passes through the effects in order, from the 1st to the last. The ← →
    arrows move an effect within the chain.
  - The button with the light turns the effect on and off, without clicks.
  - The sliders are the effect's knobs.
  - Settings are saved automatically.
- **Wah-wah from a MIDI pedal**: connect an expression pedal (or a MIDI controller with a
  pedal) and move it. The first MIDI controller you move becomes the wah pedal. "Przypisz
  inny pedał" (Assign another pedal) lets you change it. Without a pedal, the wah is set by
  the "Pozycja" (Position) slider.
- **"Gitara podłączona do" (Guitar connected to)**: the sound card input your guitar is
  plugged into.
- **"Gitara" (Guitar)** and **"Z efektami" (With effects)**: the level at the sound card
  input and after the effects (this is what goes to the recorder). Red means too loud. At
  the input, turn down the gain on the sound card; after the effects, turn down "Głośność"
  (Volume) in the drive effects.
- **"Miks" (Mix)** and **"Ja" (Me)**: headphone volume of what comes back from the recorder
  and of your own guitar (without the network delay). Double-click sets 0 dB.
- At the bottom: connection status (buffer, lost packets, ping).

The app automatically connects the `in` input to the selected sound card input, the
`out_l`/`out_r` outputs to its outputs, and `midi_in` to all MIDI devices, including ones
connected later.

## Monitoring latency

The guitar sound in the headphones passes through the sound card and the computer. The
latency depends mainly on the PipeWire audio buffer; the effects add at most 0.15 ms. The
default PipeWire buffer is usually 1024 samples: about 21 ms each way, which is already
audible.

That's why the app asks PipeWire for a 128-sample buffer (2.7 ms) while it is running. The
setting affects all audio on the computer, but only as long as gcompanion is running; after
it closes, PipeWire goes back to its own setting. If the computer can't keep up (audio
dropouts), the app saves a buffer twice as large and asks you to restart it. The current
buffer is shown at the bottom of the window. An external (USB) audio interface gives the
lowest latency.

Chorus, flanger and delay add delayed copies of the sound by design: that's part of the
effect.

## Requirements

Ubuntu with PipeWire, the packages `pipewire-jack`, `libjack-jackd2-dev`, `build-essential`,
`git`, and Rust (stable, via `rustup`). The recorder and this app must speak the same
protocol version (currently 4), so build both from current sources.

## Installation

```bash
git clone https://github.com/sybir6502/gcompanion.git
cd gcompanion
./install.sh
```

The script builds the app and adds it to the applications menu (with an icon). Without
installing: `cargo build --release` and `pw-jack target/release/gcompanion`.

## If the recorder doesn't show up

- Both computers must be on the same local network (the same Wi-Fi network or a cable).
- The recorder announces itself on UDP port 9499. If a firewall (`ufw`) is active, it has to
  be allowed: `sudo ufw allow 9499/udp`. On the recorder's computer, its input ports must be
  allowed too (9501-9504 by default).
- Both sides must use the same sample rate (usually 48000 Hz). The app tells you if they
  differ.

## For developers

The protocol, networking (`netaudio`) and effects (`dsp`, the `pedalboard` module) live in
the recorder repository (a git dependency). To build against a local copy of the recorder
next to this one, create `.cargo/config.toml`:

```toml
[patch."https://github.com/sybir6502/recorder"]
netaudio = { path = "../recorder/crates/netaudio" }
dsp = { path = "../recorder/crates/dsp" }
```

Source files:

- `src/audio.rs`: JACK client for the whole run time. Effects chain, MIDI; it receives the
  networking parts through a queue.
- `src/pedals.rs`: effect cards in the window.
- `src/gui.rs`: the window.
- `src/link.rs` and `src/discovery.rs`: connection to the recorder and its announcements.
  These two files are shared with [acompanion](https://github.com/sybir6502/acompanion).
- `src/config.rs`: configuration in `~/.config/gcompanion/config.json`.
