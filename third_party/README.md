# third_party/

Vendored open-source C libraries (browser engine, TLS...), each with its license. Wrapped behind Rust interfaces.

- `devdb/`: the notices for the two device lists inside the OS
  (SDL_GameControllerDB, zlib; Android's interop database, Apache 2.0).
  The lists' text is downloaded into `local/dl/`, never committed;
  `cargo xtask devdb` packs it into `services/devdb/data/`, which is. The
  OS build copies these notices to the card for people to read.
