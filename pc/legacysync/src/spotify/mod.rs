//! Spotify's library for the X51v's Music app (K12c, R786;
//! docs/design/spotify.md): the playlists, liked songs, albums, recently
//! played and search the owner's own Web API app gives, read on the PC and
//! handed over as short lines.
//!
//! Rule 0. Remote-control apps keep the account's token on the device and
//! parse the service's JSON there. Ours keeps the sign-in on the PC alone
//! (the token sealed to the Windows account, never sent to the X51v), and
//! cuts a 60-100 KB page of JSON to the ~5 KB its screens show, so the
//! device opens no connection to Spotify and needs no JSON or second TLS
//! session.

pub mod auth;
pub mod http;
pub mod json;
pub mod library;
pub mod player;
mod seal;
pub mod service;

#[cfg(test)]
mod tests;
