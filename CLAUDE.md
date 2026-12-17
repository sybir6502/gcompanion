# Zasady projektu

- Rozmowa i dokumentacja po polsku; kod, komentarze i nazwy w kodzie po angielsku.
  Wyjątek: `README.md` jest po angielsku, a `README.pl.md` to jego polska wersja;
  przy zmianach aktualizować oba.
- Tylko Linux (Ubuntu), audio przez API JACK (w praktyce PipeWire). Bez cpal i bez Windows/macOS.
- gcompanion to program dla gitarzysty do sesji nagraniowej z `recorder`
  (https://github.com/sybir6502/recorder). Protokół i biblioteki `netaudio` i `dsp` (efekty) są
  w tamtym repozytorium (zależność z gita; opis: `docs/PROTOCOL.md` recordera). Zmiany
  protokołu i efektów robimy tam, a tu tylko podnosimy zależność. Do pracy na obu naraz:
  lokalny `.cargo/config.toml` z `[patch]` na katalog recordera (nie trafia do gita).
- Część sieciowa (`link.rs`, `discovery.rs`) jest wspólna z acompanion - poprawki
  przenosimy do obu repozytoriów.
- Interfejs ma być prosty: muzyk nie podaje adresów ani parametrów technicznych; program
  dobiera je sam (recorder znajduje przez ogłoszenia w sieci).

## Wątek audio (callback JACK i wszystko, co wywołuje)

- Zero alokacji, locków, I/O (także gniazd sieciowych), logowania i panik na danych
  wejściowych. W buildach debug globalny alokator `assert_no_alloc` przerywa program przy
  alokacji w callbacku.
- Komunikacja z resztą programu tylko przez kolejki `rtrb` i atomiki. Sieć obsługują
  osobne wątki z `netaudio`.

## Przed commitem

`cargo fmt`, `cargo clippy --all-targets`, `cargo test` bez błędów i ostrzeżeń.
