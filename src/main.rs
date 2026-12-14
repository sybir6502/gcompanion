//! gcompanion: a guitarist's window for a recording session with `recorder` on a LAN.
//! The guitar goes through a chain of pedals (wah on a MIDI expression pedal, drives,
//! chorus, flanger, delay) to the recorder and the headphones; the program finds the
//! recorder by itself and plays the monitor mix that comes back.

mod audio;
mod config;
mod discovery;
mod gui;
mod link;
mod pedals;

// In debug builds any allocation inside the audio callback aborts the program.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOC: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

fn main() -> anyhow::Result<()> {
    let config = config::Config::load();
    // For tests and special setups: leave the ports unconnected (connect them by hand).
    let connect = !std::env::args().any(|a| a == "--no-connect");
    let wah_pedal = config
        .wah_pedal
        .map_or(audio::NO_PEDAL, |(ch, cc)| audio::pedal_code(ch, cc));
    let result = match audio::Audio::start(&config.pedals, wah_pedal) {
        Ok(audio) => {
            if connect {
                audio.connect_guitar(config.input.as_deref());
                audio.connect_headphones();
                audio.connect_midi();
            }
            gui::run(audio, config, connect)
        }
        Err(e) => {
            eprintln!("{e:#}");
            gui::error_window(format!("{e:#}"))
        }
    };
    result.map_err(|e| anyhow::anyhow!("nie udało się otworzyć okna: {e}"))
}
