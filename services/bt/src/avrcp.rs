//! AVRCP over AVCTP: a headset's buttons as media keys (this side the
//! target), and its volume set by this side where it supports AVRCP 1.4's
//! absolute volume (this side the controller). No allocation and no I/O.
//!
//! Rule 0. Windows Mobile's AVRCP plug-in passes the buttons through and
//! nothing else, so the X51v scales the sound down and the headset scales
//! it again: two volumes, and quiet listening throws away the encoder's
//! bits. Ours asks whether the headset has absolute volume; where it does,
//! the one volume is the headset's own (the stream stays at full scale,
//! ADR-0033 R5), and a change on the headset comes back as a note; where
//! it doesn't, the caller scales the PCM as before. Every length is
//! checked against the packet; a command not handled here is answered
//! NOT IMPLEMENTED, never ignored (a headset waits on an answer).

/// AVCTP's profile identifier for AV remote control.
const PID: [u8; 2] = [0x11, 0x0E];
/// The Bluetooth SIG's company ID, for AVRCP's own vendor commands.
const BT_SIG: [u8; 3] = [0x00, 0x19, 0x58];

/// AV/C command and response types.
mod ctype {
    pub const CONTROL: u8 = 0x0;
    pub const STATUS: u8 = 0x1;
    pub const NOTIFY: u8 = 0x3;
    pub const NOT_IMPLEMENTED: u8 = 0x8;
    pub const ACCEPTED: u8 = 0x9;
    pub const REJECTED: u8 = 0xA;
    pub const STABLE: u8 = 0xC;
    pub const CHANGED: u8 = 0xD;
    pub const INTERIM: u8 = 0xF;
}

/// AV/C opcodes.
mod opcode {
    pub const VENDOR: u8 = 0x00;
    pub const UNIT_INFO: u8 = 0x30;
    pub const SUBUNIT_INFO: u8 = 0x31;
    pub const PASS_THROUGH: u8 = 0x7C;
}

/// AVRCP's PDUs (vendor dependent, the SIG's).
mod pdu {
    pub const GET_CAPABILITIES: u8 = 0x10;
    pub const REGISTER_NOTIFICATION: u8 = 0x31;
    pub const SET_ABSOLUTE_VOLUME: u8 = 0x50;
}

/// Notification events.
mod event {
    pub const PLAYBACK_STATUS: u8 = 0x01;
    pub const VOLUME_CHANGED: u8 = 0x0D;
}

/// The panel subunit (type 9, id 0).
const PANEL: u8 = 0x48;

/// A headset's button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// Play.
    Play,
    /// Pause.
    Pause,
    /// Stop.
    Stop,
    /// Next track.
    Next,
    /// Previous track.
    Previous,
    /// Volume up (a headset without absolute volume).
    VolumeUp,
    /// Volume down.
    VolumeDown,
}

/// What a packet meant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Nothing for the caller.
    Nothing,
    /// A button pressed.
    Key(Key),
    /// The headset has absolute volume: the caller stops scaling PCM.
    AbsoluteVolume,
    /// The headset's volume is now this (0-127), set on the headset.
    Volume(u8),
}

/// What the OS's player does for a headset's button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    /// Play if paused, pause if playing.
    Toggle,
    /// The next song.
    Next,
    /// Back a song (or to the song's start).
    Back,
    /// The volume stepped by this much (0-100's).
    Volume(i8),
    /// Nothing to do.
    Nothing,
}

/// The player's answer to `key` with a song in (`song`) and paused or
/// not: Play and Pause follow the player's own state, so a Play while it
/// plays (a headset that lost count of it) changes nothing.
#[must_use]
pub const fn act(key: Key, song: bool, paused: bool) -> Act {
    match key {
        Key::Play if song && paused => Act::Toggle,
        Key::Pause | Key::Stop if song && !paused => Act::Toggle,
        Key::Next => Act::Next,
        Key::Previous => Act::Back,
        Key::VolumeUp => Act::Volume(6),
        Key::VolumeDown => Act::Volume(-6),
        _ => Act::Nothing,
    }
}

/// The OS's volume (0-100, R764) as AVRCP's (0-127): the headset's own
/// taper makes it loudness, as the codec's does on the speaker.
#[must_use]
pub fn volume_of_level(level: u8) -> u8 {
    ((u16::from(level.min(100)) * 127 + 50) / 100) as u8
}

/// AVRCP's volume (0-127) as the OS's (0-100).
#[must_use]
pub fn level_of_volume(v: u8) -> u8 {
    ((u16::from(v.min(127)) * 100 + 63) / 127) as u8
}

/// One headset's AVCTP channel.
#[derive(Clone, Debug)]
pub struct Remote {
    label: u8,
    playing: bool,
    /// The headset said it has absolute volume.
    absolute: bool,
    /// Our volume-changed registration is waiting (its label).
    watching: Option<u8>,
    /// Absolute volume refused ([`Remote::refuse_absolute`]).
    never_absolute: bool,
    /// The volume the headset was last known to hold (0-127): its answer
    /// to our set, an interim or a change. A report of this same value is
    /// no turn of its wheel.
    known: Option<u8>,
    /// The volume we last set (0-127): a report of it is our set echoed.
    pending: Option<u8>,
}

impl Default for Remote {
    fn default() -> Self {
        Self::new()
    }
}

/// An AVCTP packet with an AV/C frame into a fresh buffer, sent.
fn avc(send: &mut dyn FnMut(&[u8]), label: u8, response: bool, ct: u8, op: u8, operands: &[u8]) {
    let mut b = [0u8; 64];
    b[0] = label << 4 | u8::from(response) << 1;
    b[1..3].copy_from_slice(&PID);
    b[3] = ct;
    b[4] = PANEL;
    b[5] = op;
    let n = operands.len().min(b.len() - 6);
    b[6..6 + n].copy_from_slice(&operands[..n]);
    send(&b[..6 + n]);
}

/// A vendor-dependent AVRCP PDU's operands: company, PDU, single packet,
/// the parameters' length, the parameters.
fn vendor(pdu: u8, params: &[u8], out: &mut [u8; 32]) -> usize {
    out[..3].copy_from_slice(&BT_SIG);
    out[3] = pdu;
    out[4] = 0;
    out[5..7].copy_from_slice(&(params.len() as u16).to_be_bytes());
    out[7..7 + params.len()].copy_from_slice(params);
    7 + params.len()
}

impl Remote {
    /// A channel just opened.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            label: 0,
            playing: false,
            absolute: false,
            watching: None,
            never_absolute: false,
            known: None,
            pending: None,
        }
    }

    /// Absolute volume never used with this headset (one known to
    /// mishandle it: Android's interop list): its volume stays ours, the
    /// PCM scaled.
    pub fn refuse_absolute(&mut self) {
        self.never_absolute = true;
    }

    /// Whether the headset keeps the volume itself.
    #[must_use]
    pub fn absolute(&self) -> bool {
        self.absolute
    }

    fn next_label(&mut self) -> u8 {
        self.label = (self.label + 1) & 0x0F;
        self.label
    }

    /// Begins (the channel is open): asks which events the headset has.
    pub fn begin(&mut self, send: &mut dyn FnMut(&[u8])) {
        let l = self.next_label();
        let mut v = [0u8; 32];
        let n = vendor(pdu::GET_CAPABILITIES, &[0x03], &mut v);
        avc(send, l, false, ctype::STATUS, opcode::VENDOR, &v[..n]);
    }

    /// Sets the headset's volume (0-127), where it has absolute volume.
    pub fn set_volume(&mut self, v: u8, send: &mut dyn FnMut(&[u8])) {
        if self.absolute {
            self.pending = Some(v.min(0x7F));
            let l = self.next_label();
            let mut o = [0u8; 32];
            let n = vendor(pdu::SET_ABSOLUTE_VOLUME, &[v.min(0x7F)], &mut o);
            avc(send, l, false, ctype::CONTROL, opcode::VENDOR, &o[..n]);
        }
    }

    /// Playback started or stopped (the headset may have asked to hear).
    pub fn playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    fn watch(&mut self, send: &mut dyn FnMut(&[u8])) {
        let l = self.next_label();
        self.watching = Some(l);
        let mut o = [0u8; 32];
        let n = vendor(
            pdu::REGISTER_NOTIFICATION,
            &[event::VOLUME_CHANGED, 0, 0, 0, 0],
            &mut o,
        );
        avc(send, l, false, ctype::NOTIFY, opcode::VENDOR, &o[..n]);
    }

    /// A packet from the headset.
    pub fn input(&mut self, p: &[u8], send: &mut dyn FnMut(&[u8])) -> Note {
        // AVCTP: one packet, our profile, then at least an AV/C header.
        if p.len() < 6 || (p[0] >> 2) & 3 != 0 {
            return Note::Nothing;
        }
        let label = p[0] >> 4;
        let response = p[0] & 2 != 0;
        if p[1..3] != PID {
            if !response {
                // Another profile: AVCTP's invalid-PID answer.
                send(&[label << 4 | 3, p[1], p[2]]);
            }
            return Note::Nothing;
        }
        let (ct, op, ops) = (p[3] & 0x0F, p[5], &p[6..]);
        if response {
            return self.answer(label, ct, op, ops, send);
        }
        match op {
            opcode::PASS_THROUGH if ops.len() >= 2 => {
                avc(send, label, true, ctype::ACCEPTED, op, ops);
                // Pressed only (state bit 0x80 is the release).
                if ops[0] & 0x80 != 0 {
                    return Note::Nothing;
                }
                let key = match ops[0] & 0x7F {
                    0x44 => Key::Play,
                    0x46 => Key::Pause,
                    0x45 => Key::Stop,
                    0x4B => Key::Next,
                    0x4C => Key::Previous,
                    0x41 => Key::VolumeUp,
                    0x42 => Key::VolumeDown,
                    _ => return Note::Nothing,
                };
                Note::Key(key)
            }
            opcode::UNIT_INFO => {
                avc(
                    send,
                    label,
                    true,
                    ctype::STABLE,
                    op,
                    &[0x07, PANEL, BT_SIG[0], BT_SIG[1], BT_SIG[2]],
                );
                Note::Nothing
            }
            opcode::SUBUNIT_INFO => {
                avc(
                    send,
                    label,
                    true,
                    ctype::STABLE,
                    op,
                    &[0x07, PANEL, 0xFF, 0xFF, 0xFF],
                );
                Note::Nothing
            }
            opcode::VENDOR => self.vendor_command(label, ct, ops, send),
            _ => {
                avc(send, label, true, ctype::NOT_IMPLEMENTED, op, ops);
                Note::Nothing
            }
        }
    }

    /// The headset's vendor-dependent command (this side the target).
    fn vendor_command(
        &mut self,
        label: u8,
        ct: u8,
        ops: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Note {
        let not = |send: &mut dyn FnMut(&[u8])| {
            avc(
                send,
                label,
                true,
                ctype::NOT_IMPLEMENTED,
                opcode::VENDOR,
                ops,
            );
            Note::Nothing
        };
        let Some(params) = params(ops) else {
            return not(send);
        };
        let mut o = [0u8; 32];
        match (ops[3], params) {
            (pdu::GET_CAPABILITIES, [2]) => {
                let n = vendor(
                    pdu::GET_CAPABILITIES,
                    &[2, 1, BT_SIG[0], BT_SIG[1], BT_SIG[2]],
                    &mut o,
                );
                avc(send, label, true, ctype::STABLE, opcode::VENDOR, &o[..n]);
            }
            (pdu::GET_CAPABILITIES, [3]) => {
                let n = vendor(
                    pdu::GET_CAPABILITIES,
                    &[3, 1, event::PLAYBACK_STATUS],
                    &mut o,
                );
                avc(send, label, true, ctype::STABLE, opcode::VENDOR, &o[..n]);
            }
            (pdu::REGISTER_NOTIFICATION, [event::PLAYBACK_STATUS, ..]) if ct == ctype::NOTIFY => {
                // Interim now: playing (1) or paused (2).
                let state = if self.playing { 1 } else { 2 };
                let n = vendor(
                    pdu::REGISTER_NOTIFICATION,
                    &[event::PLAYBACK_STATUS, state],
                    &mut o,
                );
                avc(send, label, true, ctype::INTERIM, opcode::VENDOR, &o[..n]);
            }
            _ => return not(send),
        }
        Note::Nothing
    }

    /// The headset's answer to this side's command.
    fn answer(
        &mut self,
        label: u8,
        ct: u8,
        op: u8,
        ops: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Note {
        if op != opcode::VENDOR {
            return Note::Nothing;
        }
        let Some(params) = params(ops) else {
            return Note::Nothing;
        };
        match (ops[3], ct, params) {
            (pdu::GET_CAPABILITIES, ctype::STABLE, [3, n, events @ ..]) => {
                let events = &events[..usize::from(*n).min(events.len())];
                if events.contains(&event::VOLUME_CHANGED) && !self.absolute && !self.never_absolute
                {
                    self.absolute = true;
                    self.watch(send);
                    return Note::AbsoluteVolume;
                }
                Note::Nothing
            }
            (pdu::REGISTER_NOTIFICATION, ctype::INTERIM, [event::VOLUME_CHANGED, v])
                if self.watching == Some(label) =>
            {
                self.reported(v & 0x7F)
            }
            (pdu::REGISTER_NOTIFICATION, ctype::CHANGED, [event::VOLUME_CHANGED, v])
                if self.watching == Some(label) =>
            {
                // A notification fires once: registered again.
                self.watch(send);
                self.reported(v & 0x7F)
            }
            (pdu::REGISTER_NOTIFICATION, ctype::REJECTED | ctype::NOT_IMPLEMENTED, _) => {
                self.watching = None;
                Note::Nothing
            }
            // Our set answered with the level the headset took (its own
            // steps may round it, the A50's do): held as known, never a
            // turn of its wheel. os-0038: taking it as one sent the OS's
            // level back, rounded again, 499 times in 20 s (50, 44, 50 ...),
            // the radio flooded and the music garbled.
            (pdu::SET_ABSOLUTE_VOLUME, ctype::ACCEPTED, [v]) => {
                self.known = Some(v & 0x7F);
                Note::Nothing
            }
            _ => Note::Nothing,
        }
    }

    /// A volume the headset reports (an interim or a change): a turn of its
    /// wheel only when it is neither the level it was known to hold nor
    /// our own set echoed back.
    fn reported(&mut self, v: u8) -> Note {
        let echo = self.known == Some(v) || self.pending == Some(v);
        self.known = Some(v);
        if echo {
            Note::Nothing
        } else {
            self.pending = None;
            Note::Volume(v)
        }
    }
}

/// A vendor-dependent PDU's parameters, if it is the SIG's, one packet,
/// and its length fits.
fn params(ops: &[u8]) -> Option<&[u8]> {
    if ops.len() < 7 || ops[..3] != BT_SIG || ops[4] & 3 != 0 {
        return None;
    }
    let n = usize::from(u16::from_be_bytes([ops[5], ops[6]]));
    ops.get(7..7 + n)
}
