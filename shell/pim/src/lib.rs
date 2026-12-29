//! The organiser's shared parts: one store for appointments, contacts,
//! tasks and notes ([`store`]) and calendar arithmetic ([`date`]). No
//! drawing and no I/O: the shell draws, the device reads and writes the
//! card.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
// A picture's pixels built for speed in a crate built for size.
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod agenda;
pub mod alarm;
pub mod birthdays;
pub mod calc;
pub mod contact;
pub mod date;
pub mod dav;
pub mod davsync;
pub mod expr;
pub mod ics;
pub mod icspatch;
pub mod jpeg;
pub mod jpeg_out;
pub mod json;
pub mod keep;
pub mod left_out;
pub mod lunar;
pub mod net;
pub mod phone;
pub mod quick;
pub mod remind;
pub mod repeat;
pub mod store;
pub mod tasksync;
pub mod todo;
pub mod vcard;
pub mod zone;
