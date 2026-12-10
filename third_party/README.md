# third_party/

Vendored open-source C libraries (browser engine, TLS...), each with its license. Wrapped behind Rust interfaces.

- `devdb/`: the notices for the two Bluetooth device lists the OS card
  carries (SDL_GameControllerDB, zlib; Android's interop database,
  Apache 2.0). The lists themselves are downloaded into `local/dl/` and
  packed by `cargo xtask devdb`, never committed; the OS build copies
  these notices to the card beside them.
