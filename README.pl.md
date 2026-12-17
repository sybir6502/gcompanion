# gcompanion

[English](README.md) | **Polski**

Program dla gitarzysty do sesji nagraniowej z
[recorderem](https://github.com/sybir6502/recorder) w sieci lokalnej. Gitara przechodzi
przez efekty i idzie do recordera (jedna ścieżka) oraz do słuchawek. Z recordera wraca
miks reszty zespołu. Program sam znajduje recorder w sieci, nie trzeba wpisywać adresów.

## Co jest w oknie

- **Twoje imię**: tak recorder podpisze Twoją ścieżkę (domyślnie nazwa komputera).
- **Znalezione sesje**: projekty recorderów działających w sieci. „Dołącz” wysyła gitarę
  na wolne wejście recordera. Program zapamiętuje projekt i przy następnym uruchomieniu
  dołącza do niego sam. „Rozłącz” kończy wysyłanie.
- **Lampka**: czerwone „NAGRYWANIE”, gdy realizator nagrywa, zielone „odtwarzanie” albo
  „stop”, z zegarem utworu.
- **Efekty**: wah-wah, fuzz oktawowy, fuzz, boost, overdrive, distortion, chorus, flanger
  i delay.
  - Gitara przechodzi przez efekty po kolei, od 1. do ostatniego. Strzałki ← → przesuwają
    efekt w łańcuchu.
  - Przycisk z lampką włącza i wyłącza efekt, bez trzasków.
  - Suwaki to gałki efektu.
  - Ustawienia zapisują się same.
- **Wah-wah z pedału MIDI**: podłącz pedał ekspresji (albo sterownik MIDI z pedałem) i nim
  porusz. Pierwszy poruszony kontroler MIDI zostaje pedałem wah. „Przypisz inny pedał”
  pozwala zmienić go na inny. Bez pedału wah ustawia suwak „Pozycja”.
- **Gitara podłączona do**: wejście karty dźwiękowej, w które wpięta jest gitara.
- **Gitara** i **Z efektami**: poziom na wejściu karty i po efektach (to idzie do
  recordera). Czerwone znaczy za głośno. Na wejściu skręć wtedy wzmocnienie na karcie,
  a po efektach ścisz „Głośność” w przesterach.
- **Miks** i **Ja**: głośność w słuchawkach tego, co przychodzi z recordera, i własnej
  gitary (bez opóźnienia sieci). Dwuklik ustawia 0 dB.
- Na dole: stan połączenia (bufor, zgubione pakiety, ping).

Program sam podłącza wejście `in` do wybranego wejścia karty, wyjścia `out_l`/`out_r` do
jej wyjść, a `midi_in` do wszystkich urządzeń MIDI, także podłączonych później.

## Opóźnienie odsłuchu

Dźwięk gitary w słuchawkach przechodzi przez kartę dźwiękową i komputer. Opóźnienie
zależy głównie od bufora dźwięku PipeWire, a efekty dodają najwyżej 0,15 ms.
Domyślny bufor PipeWire to zwykle 1024 próbki: około 21 ms w każdą stronę, co już słychać.

Dlatego program prosi PipeWire o bufor 128 próbek (2,7 ms) na czas swojego działania.
Ustawienie dotyczy całego dźwięku komputera, ale tylko dopóki gcompanion działa; po
zamknięciu PipeWire wraca do swojego. Jeśli komputer nie nadąża (przerwy w dźwięku),
program zapisuje dwa razy większy bufor i prosi o ponowne uruchomienie. Obecny bufor
widać na dole okna. Najmniejsze opóźnienie daje zewnętrzny interfejs audio (USB).

Chorus, flanger i delay z założenia dokładają opóźnione kopie dźwięku: to część efektu.

## Wymagania

Ubuntu z PipeWire, pakiety `pipewire-jack`, `libjack-jackd2-dev`, `build-essential`,
`git` i Rust (stable, przez `rustup`). Recorder i ten program muszą mówić tą samą wersją
protokołu (teraz 4), więc oba buduje się z aktualnych źródeł.

## Instalacja

```bash
git clone https://github.com/sybir6502/gcompanion.git
cd gcompanion
./install.sh
```

Skrypt buduje program i dodaje go do menu programów (z ikoną). Bez instalacji:
`cargo build --release` i `pw-jack target/release/gcompanion`.

## Gdy recorder się nie pokazuje

- Oba komputery muszą być w tej samej sieci lokalnej (ta sama sieć Wi-Fi albo kabel).
- Recorder ogłasza się na porcie UDP 9499. Jeśli działa zapora (`ufw`), trzeba go
  wpuścić: `sudo ufw allow 9499/udp`. Na komputerze z recorderem trzeba też wpuścić porty
  jego wejść (domyślnie 9501-9504).
- Obie strony muszą mieć tę samą częstotliwość próbkowania (zwykle 48000 Hz). Program
  mówi, gdy jest inaczej.

## Dla programisty

Protokół, sieć (`netaudio`) i efekty (`dsp`, moduł `pedalboard`) są w repozytorium
recordera (zależność z gita). Żeby budować z lokalną kopią recordera obok, utwórz
`.cargo/config.toml`:

```toml
[patch."https://github.com/sybir6502/recorder"]
netaudio = { path = "../recorder/crates/netaudio" }
dsp = { path = "../recorder/crates/dsp" }
```

Pliki źródłowe:

- `src/audio.rs`: klient JACK przez cały czas działania. Łańcuch efektów, MIDI;
  części sieciowe dostaje kolejką.
- `src/pedals.rs`: karty efektów w oknie.
- `src/gui.rs`: okno.
- `src/link.rs` i `src/discovery.rs`: połączenie z recorderem i jego ogłoszenia. Te dwa
  pliki są wspólne z [acompanion](https://github.com/sybir6502/acompanion).
- `src/config.rs`: konfiguracja w `~/.config/gcompanion/config.json`.
