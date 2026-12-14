//! The JACK client: the guitar input `in`, the MIDI input `midi_in` (an expression pedal
//! for the wah) and headphone outputs `out_l` / `out_r`. It lives as long as the program,
//! so the guitarist plays through the pedals before joining a recorder.
//!
//! The guitar goes through the pedalboard; the result goes to the recorder (one channel)
//! and, with the monitor mix that comes back, to both ears. Joining hands the audio
//! thread the network parts ([`Net`]) through a queue; parts it no longer uses come back
//! through another queue, to be dropped outside the audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use anyhow::{Context, Result};
use dsp::{Pedalboard, PedalboardSettings};
use netaudio::{AudioChunk, PlayoutHistory, Receiver, SendQueue, UNKNOWN};

/// Longest JACK block handled (longer ones are silent).
const MAX_FRAMES: usize = 8192;

/// No MIDI controller assigned to the wah: the next one moved is taken.
pub const NO_PEDAL: u32 = 0;

/// A MIDI controller as stored in [`Monitor::wah_pedal`]: channel 0-15, controller 0-127.
pub fn pedal_code(channel: u8, controller: u8) -> u32 {
    0x1_0000 | ((channel as u32 & 0x0f) << 8) | (controller as u32 & 0x7f)
}

/// The channel and controller of a [`pedal_code`], `None` for [`NO_PEDAL`].
pub fn pedal_of(code: u32) -> Option<(u8, u8)> {
    (code & 0x1_0000 != 0).then_some((((code >> 8) & 0x0f) as u8, (code & 0x7f) as u8))
}

/// Levels the window sets and the audio thread reads (f32 bits), and what the audio
/// thread reports (meters are peaks since the last read).
pub struct Monitor {
    pub mix_gain: AtomicU32,
    pub self_gain: AtomicU32,
    /// The guitar as it comes in, and after the pedals.
    pub input_peak: AtomicU32,
    pub output_peak: AtomicU32,
    pub mix_peak: AtomicU32,
    /// The MIDI controller that moves the wah ([`pedal_code`]), or [`NO_PEDAL`].
    pub wah_pedal: AtomicU32,
    /// The wah position, 0..=1 (f32 bits).
    pub wah_position: AtomicU32,
    /// A MIDI controller moved lately (for the window's light).
    pub midi_seen: AtomicBool,
    /// Input + output latency of this computer, frames (for `heard`).
    pub latency: AtomicU64,
    pub xruns: AtomicU64,
}

impl Monitor {
    fn new(wah_pedal: u32) -> Monitor {
        Monitor {
            mix_gain: AtomicU32::new(1f32.to_bits()),
            self_gain: AtomicU32::new(1f32.to_bits()),
            input_peak: AtomicU32::new(0),
            output_peak: AtomicU32::new(0),
            mix_peak: AtomicU32::new(0),
            wah_pedal: AtomicU32::new(wah_pedal),
            wah_position: AtomicU32::new(0.5f32.to_bits()),
            midi_seen: AtomicBool::new(false),
            latency: AtomicU64::new(0),
            xruns: AtomicU64::new(0),
        }
    }

    pub fn set(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Relaxed);
    }

    pub fn get(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Relaxed))
    }

    pub fn take_peak(a: &AtomicU32) -> f32 {
        f32::from_bits(a.swap(0, Relaxed))
    }

    fn note_peak(a: &AtomicU32, v: f32) {
        a.fetch_max(v.to_bits(), Relaxed);
    }
}

/// What the audio thread needs to stream to a recorder and play its monitor mix.
pub struct Net {
    pub queue: SendQueue,
    pub incoming: rtrb::Consumer<AudioChunk>,
    pub receiver: Receiver,
    pub history: PlayoutHistory,
    /// Channels the stream carries (always 1 here).
    pub channels: usize,
}

enum ToAudio {
    Join(Box<Net>),
    Leave,
    Pedals(PedalboardSettings),
    Wah(f32),
}

/// The running JACK client and the window's ends of its queues.
pub struct Audio {
    client: jack::AsyncClient<Notifications, Process>,
    pub monitor: Arc<Monitor>,
    pub sample_rate: u32,
    pub max_block: usize,
    /// Real-time priority for network threads: just below the audio thread (they feed it).
    pub net_priority: u8,
    commands: rtrb::Producer<ToAudio>,
    trash: rtrb::Consumer<Box<Net>>,
    in_name: String,
    midi_name: String,
    out_names: Vec<String>,
}

impl Audio {
    pub fn start(pedals: &PedalboardSettings, wah_pedal: u32) -> Result<Audio> {
        let (client, _) = jack::Client::new("gcompanion", jack::ClientOptions::NO_START_SERVER)
            .context(
                "nie można połączyć się z serwerem dźwięku JACK/PipeWire \
                 (zainstaluj pipewire-jack i uruchom: pw-jack gcompanion)",
            )?;
        let sample_rate = client.sample_rate();
        let max_block = client.buffer_size() as usize;
        // SAFETY: the client pointer is valid while `client` lives.
        let audio_prio = unsafe { jack::jack_sys::jack_client_real_time_priority(client.raw()) };
        let net_priority = (audio_prio - 5).clamp(1, 99) as u8;
        let input = client.register_port("in", jack::AudioIn::default())?;
        let midi = client.register_port("midi_in", jack::MidiIn::default())?;
        let outs = [
            client.register_port("out_l", jack::AudioOut::default())?,
            client.register_port("out_r", jack::AudioOut::default())?,
        ];
        let in_name = input.name()?;
        let midi_name = midi.name()?;
        let out_names: Vec<String> = outs.iter().filter_map(|p| p.name().ok()).collect();
        let monitor = Arc::new(Monitor::new(wah_pedal));
        let mut board = Pedalboard::new(sample_rate, max_block.max(256));
        board.set(pedals);
        let (commands, from_ui) = rtrb::RingBuffer::new(16);
        let (to_trash, trash) = rtrb::RingBuffer::new(4);
        let process = Process {
            input,
            midi,
            outs,
            monitor: monitor.clone(),
            commands: from_ui,
            trash: to_trash,
            net: None,
            board,
            wet: vec![0.0; MAX_FRAMES],
            clock: 0,
            last: None,
            gains: (1.0, 1.0),
        };
        let client = client.activate_async(
            Notifications {
                monitor: monitor.clone(),
            },
            process,
        )?;
        Ok(Audio {
            client,
            monitor,
            sample_rate,
            max_block,
            net_priority,
            commands,
            trash,
            in_name,
            midi_name,
            out_names,
        })
    }

    /// The sound buffer now, frames.
    pub fn buffer_size(&self) -> u32 {
        self.client.as_client().buffer_size()
    }

    /// Starts streaming with `net` (instead of what streamed before).
    pub fn join(&mut self, net: Net) {
        self.collect();
        let _ = self.commands.push(ToAudio::Join(Box::new(net)));
    }

    /// Stops streaming.
    pub fn leave(&mut self) {
        self.collect();
        let _ = self.commands.push(ToAudio::Leave);
    }

    /// New pedal settings; false when the queue is full (try again later).
    pub fn set_pedals(&mut self, pedals: &PedalboardSettings) -> bool {
        self.collect();
        self.commands.push(ToAudio::Pedals(*pedals)).is_ok()
    }

    /// Moves the wah from the window (the MIDI pedal moves it too).
    pub fn set_wah(&mut self, position: f32) {
        let _ = self.commands.push(ToAudio::Wah(position));
    }

    /// Drops what the audio thread gave back; call now and then.
    pub fn collect(&mut self) {
        while self.trash.pop().is_ok() {}
    }

    /// Notes this computer's latency (input + output, as JACK reports it for what is
    /// connected now); call about once a second.
    pub fn measure_latency(&self) {
        let client = self.client.as_client();
        let latency = |name: Option<&String>, kind| {
            name.and_then(|n| client.port_by_name(n))
                .and_then(|p| p.get_latency_range(kind).ok())
                .map_or(0, |(_, max)| max)
        };
        let frames = latency(Some(&self.in_name), jack::LatencyType::Capture)
            + latency(self.out_names.first(), jack::LatencyType::Playback);
        self.monitor.latency.store(frames as u64, Relaxed);
    }

    /// The sound card's inputs, for choosing the one the guitar is plugged into.
    pub fn capture_ports(&self) -> Vec<String> {
        let flags = jack::PortFlags::IS_OUTPUT | jack::PortFlags::IS_PHYSICAL;
        self.client.as_client().ports(None, Some("audio"), flags)
    }

    /// Connects the guitar input to `port` only (`None`: the first input of the card).
    pub fn connect_guitar(&self, port: Option<&str>) {
        let client = self.client.as_client();
        let capture = self.capture_ports();
        let wanted = port
            .filter(|p| capture.iter().any(|c| c == p))
            .or(capture.first().map(String::as_str));
        if let Some(me) = client.port_by_name(&self.in_name) {
            for other in me.get_connections().into_iter().flatten() {
                if Some(other.as_str()) != wanted {
                    let _ = client.disconnect_ports_by_name(&other, &self.in_name);
                }
            }
        }
        if let Some(src) = wanted {
            let _ = client.connect_ports_by_name(src, &self.in_name);
        }
    }

    /// Connects the headphone outputs to the first playback ports.
    pub fn connect_headphones(&self) {
        let client = self.client.as_client();
        let flags = jack::PortFlags::IS_INPUT | jack::PortFlags::IS_PHYSICAL;
        let playback = client.ports(None, Some("audio"), flags);
        if !playback.is_empty() {
            for (src, dst) in self.out_names.iter().zip(playback.iter().cycle()) {
                let _ = client.connect_ports_by_name(src, dst);
            }
        }
    }

    /// Connects every MIDI device to the MIDI input (also ones plugged in later: call now
    /// and then).
    pub fn connect_midi(&self) {
        let client = self.client.as_client();
        let flags = jack::PortFlags::IS_OUTPUT | jack::PortFlags::IS_PHYSICAL;
        let Some(me) = client.port_by_name(&self.midi_name) else {
            return;
        };
        for src in client.ports(None, Some("midi"), flags) {
            if !me.is_connected_to(&src).unwrap_or(true) {
                let _ = client.connect_ports_by_name(&src, &self.midi_name);
            }
        }
    }
}

struct Notifications {
    monitor: Arc<Monitor>,
}

impl jack::NotificationHandler for Notifications {
    fn xrun(&mut self, _: &jack::Client) -> jack::Control {
        self.monitor.xruns.fetch_add(1, Relaxed);
        jack::Control::Continue
    }
}

struct Process {
    input: jack::Port<jack::AudioIn>,
    midi: jack::Port<jack::MidiIn>,
    outs: [jack::Port<jack::AudioOut>; 2],
    monitor: Arc<Monitor>,
    commands: rtrb::Consumer<ToAudio>,
    trash: rtrb::Producer<Box<Net>>,
    net: Option<Box<Net>>,
    board: Pedalboard,
    /// The guitar after the pedals.
    wet: Vec<f32>,
    /// Local frame clock: JACK's frame time extended to 64 bits. It keeps running through
    /// xruns, so lost cycles become gaps in the stream instead of shifting its clock.
    clock: u64,
    /// Frame time and length of the previous cycle.
    last: Option<(u32, u64)>,
    /// Mix and self gains at the end of the last block (they glide across a block).
    gains: (f32, f32),
}

impl jack::ProcessHandler for Process {
    fn process(&mut self, _: &jack::Client, ps: &jack::ProcessScope) -> jack::Control {
        let frames = ps.n_frames() as usize;
        let now = netaudio::net::now_ns();
        let frame_time = ps.last_frame_time();
        let mut skipped = 0;
        if let Some((prev, prev_len)) = self.last {
            let delta = frame_time.wrapping_sub(prev) as u64;
            self.clock += delta;
            skipped = delta.saturating_sub(prev_len);
        }
        self.last = Some((frame_time, frames as u64));
        assert_no_alloc::assert_no_alloc(|| self.take_commands());
        let midi = &self.midi;
        let (board, monitor) = (&mut self.board, &self.monitor);
        assert_no_alloc::assert_no_alloc(|| {
            for event in midi.iter(ps) {
                take_midi(event.bytes, board, monitor);
            }
        });
        let [o1, o2] = &mut self.outs;
        let mut outs = [o1.as_mut_slice(ps), o2.as_mut_slice(ps)];
        let input = self.input.as_slice(ps);
        let (net, board, monitor, gains, wet, clock) = (
            &mut self.net,
            &mut self.board,
            &self.monitor,
            &mut self.gains,
            &mut self.wet,
            self.clock,
        );
        assert_no_alloc::assert_no_alloc(|| {
            run_block(
                net,
                board,
                monitor,
                gains,
                (input, wet, &mut outs),
                (clock, skipped, frames, now),
            );
        });
        jack::Control::Continue
    }
}

impl Process {
    /// Applies the window's commands. Parts replaced go to the trash; a command waits
    /// while the trash is full (dropping them here would free memory in the audio thread).
    fn take_commands(&mut self) {
        while let Ok(cmd) = self.commands.peek() {
            let needs_trash = match cmd {
                ToAudio::Join(_) | ToAudio::Leave => self.net.is_some(),
                ToAudio::Pedals(_) | ToAudio::Wah(_) => false,
            };
            if needs_trash && self.trash.is_full() {
                return;
            }
            let Ok(cmd) = self.commands.pop() else {
                return;
            };
            let old = match cmd {
                ToAudio::Join(net) => self.net.replace(net),
                ToAudio::Leave => self.net.take(),
                ToAudio::Pedals(p) => {
                    self.board.set(&p);
                    None
                }
                ToAudio::Wah(position) => {
                    self.board.set_wah_position(position);
                    Monitor::set(&self.monitor.wah_position, position);
                    None
                }
            };
            if let Some(old) = old {
                // Room was checked above.
                if let Err(rtrb::PushError::Full(old)) = self.trash.push(old) {
                    std::mem::forget(old);
                }
            }
        }
    }
}

/// A MIDI message: the wah's controller moves the wah; with none assigned, the first
/// controller moved becomes the wah's.
fn take_midi(bytes: &[u8], board: &mut Pedalboard, m: &Monitor) {
    let &[status, controller, value, ..] = bytes else {
        return;
    };
    if status & 0xf0 != 0xb0 || controller > 0x7f || value > 0x7f {
        return;
    }
    m.midi_seen.store(true, Relaxed);
    let code = pedal_code(status & 0x0f, controller);
    let assigned = m.wah_pedal.load(Relaxed);
    if assigned == NO_PEDAL {
        m.wah_pedal.store(code, Relaxed);
    } else if assigned != code {
        return;
    }
    let position = value as f32 / 127.0;
    board.set_wah_position(position);
    Monitor::set(&m.wah_position, position);
}

/// One block: the guitar through the pedals to the network and the headphones ("me"
/// level), with the monitor mix from the network ("mix" level) in both ears.
fn run_block(
    net: &mut Option<Box<Net>>,
    board: &mut Pedalboard,
    m: &Monitor,
    gains: &mut (f32, f32),
    (input, wet, outs): (&[f32], &mut [f32], &mut [&mut [f32]; 2]),
    (clock, skipped, frames, now): (u64, u64, usize, u64),
) {
    if frames > wet.len() || input.len() < frames || outs.iter().any(|o| o.len() < frames) {
        for o in outs.iter_mut() {
            o.fill(0.0);
        }
        return;
    }
    let playout = match net.as_mut() {
        Some(n) => {
            while let Ok(chunk) = n.incoming.pop() {
                n.receiver.push(&chunk);
            }
            n.receiver.skip(skipped);
            n.receiver.process(&mut outs[..], frames, now)
        }
        None => {
            for o in outs.iter_mut() {
                o[..frames].fill(0.0);
            }
            None
        }
    };
    let wet = &mut wet[..frames];
    wet.copy_from_slice(&input[..frames]);
    board.process(wet);
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    Monitor::note_peak(&m.input_peak, peak(&input[..frames]));
    Monitor::note_peak(&m.output_peak, peak(wet));
    let (mix_to, self_to) = (Monitor::get(&m.mix_gain), Monitor::get(&m.self_gain));
    let (mix_was, self_was) = *gains;
    let step = |from: f32, to: f32, k: usize| from + (to - from) * (k + 1) as f32 / frames as f32;
    let mut mix_peak = 0.0f32;
    for out in outs.iter_mut() {
        for (k, y) in out[..frames].iter_mut().enumerate() {
            let x = *y * step(mix_was, mix_to, k);
            mix_peak = mix_peak.max(x.abs());
            *y = x + wet[k] * step(self_was, self_to, k);
        }
    }
    Monitor::note_peak(&m.mix_peak, mix_peak);
    *gains = (mix_to, self_to);
    if let Some(n) = net.as_mut() {
        n.history.record(clock, playout);
        let heard = if playout.is_some() {
            n.history.heard(clock, m.latency.load(Relaxed))
        } else {
            UNKNOWN
        };
        let channels: [&[f32]; 1] = [wet];
        n.queue
            .push(clock, heard, &channels[..n.channels.min(1)], frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsp::Pedal;

    #[test]
    fn the_guitar_goes_through_the_pedals_to_both_ears() {
        let m = Monitor::new(NO_PEDAL);
        Monitor::set(&m.self_gain, 0.5);
        let mut board = Pedalboard::new(48_000, 64);
        let guitar: Vec<f32> = (0..64)
            .map(|k| 0.4 * (k as f32 * std::f32::consts::TAU / 64.0).sin())
            .collect();
        let (mut l, mut r) = (vec![1.0f32; 64], vec![1.0f32; 64]);
        let mut wet = vec![0.0f32; MAX_FRAMES];
        let mut gains = (1.0, 0.5);
        assert_no_alloc::assert_no_alloc(|| {
            let mut outs: [&mut [f32]; 2] = [&mut l, &mut r];
            run_block(
                &mut None,
                &mut board,
                &m,
                &mut gains,
                (&guitar, &mut wet, &mut outs),
                (0, 0, 64, 0),
            );
        });
        // Every pedal off: the guitar as it is, at the "me" level.
        for (k, g) in guitar.iter().enumerate() {
            assert!((l[k] - 0.5 * g).abs() < 1e-6 && (r[k] - 0.5 * g).abs() < 1e-6);
        }
        assert_eq!(Monitor::take_peak(&m.input_peak), 0.4);
        assert_eq!(Monitor::take_peak(&m.mix_peak), 0.0);
        // A boost turned up makes it louder.
        let mut s = PedalboardSettings::default();
        s.on[Pedal::Boost.index()] = true;
        s.boost.drive = 1.0;
        board.set(&s);
        for _ in 0..100 {
            let mut outs: [&mut [f32]; 2] = [&mut l, &mut r];
            run_block(
                &mut None,
                &mut board,
                &m,
                &mut gains,
                (&guitar, &mut wet, &mut outs),
                (0, 0, 64, 0),
            );
        }
        assert!(Monitor::take_peak(&m.output_peak) > 1.0);
    }

    #[test]
    fn the_first_controller_moved_becomes_the_wah_pedal() {
        let m = Monitor::new(NO_PEDAL);
        let mut board = Pedalboard::new(48_000, 64);
        assert_no_alloc::assert_no_alloc(|| {
            // Notes are not controllers.
            take_midi(&[0x90, 60, 100], &mut board, &m);
            take_midi(&[0xb2, 11, 127], &mut board, &m);
            // Another controller does not move it.
            take_midi(&[0xb0, 7, 0], &mut board, &m);
        });
        assert_eq!(pedal_of(m.wah_pedal.load(Relaxed)), Some((2, 11)));
        assert_eq!(board.wah_position(), 1.0);
        take_midi(&[0xb2, 11, 0], &mut board, &m);
        assert_eq!(Monitor::get(&m.wah_position), 0.0);
        assert_eq!(pedal_of(NO_PEDAL), None);
    }
}
