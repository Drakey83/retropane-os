//! A pretended program for the tests: its memory a block of bytes, its
//! functions the test's own.

use std::cell::{Cell, RefCell};

use super::desk::{Desk, Input, Screen};
use super::wave::Heard;
use super::{Machine, Sys, answer, find};
use crate::windows::Rect;
use rp_ce_api::{Dll, Key};

/// Where its memory starts.
const FROM: u32 = 0x10_0000;

/// A stream of sound.
#[derive(Default)]
pub struct Said {
    pub samples: Vec<i16>,
    pub channels: usize,
    pub room: u32,
    pub played: u64,
    pub loud: u32,
    pub still: bool,
    pub over: bool,
}

type Script = Box<dyn Fn(&Pretend, u32, [u32; 4]) -> u32>;

/// The program and its device.
pub struct Pretend {
    memory: RefCell<Vec<u8>>,
    next: Cell<u32>,
    /// The last error.
    pub error: Cell<u32>,
    /// What its functions do.
    pub script: Script,
    /// The file `fgetc` reads.
    pub file: RefCell<Vec<u8>>,
    /// What the stylus and keys will do.
    pub input: RefCell<std::collections::VecDeque<Input>>,
    /// What was shown.
    pub shown: RefCell<Vec<Rect>>,
    /// Its sound: each stream's samples, room, frames heard, loudness.
    pub voices: RefCell<Vec<Said>>,
    /// The clock, ms: it goes on as the program sleeps.
    pub clock: Cell<u32>,
    /// How often the tape had a piece ready.
    pub reels: Cell<u32>,
    /// The file it keeps, how much of it was read, how often one was opened.
    pub kept: RefCell<Vec<u8>>,
    read: Cell<usize>,
    pub opened: Cell<u32>,
    desk: RefCell<Desk>,
    /// Its textures, each where it went, and its 3D frames.
    pub texels: RefCell<Vec<(u32, Vec<u16>)>>,
    pub frames: RefCell<Vec<Vec<u32>>>,
    /// The glass, the picture over it, and each time one was shown.
    pub glass: RefCell<Vec<u16>>,
    pub over: RefCell<Vec<u16>>,
    pub fronts: RefCell<Vec<bool>>,
    /// Where its textures go, and their room.
    pub solid: Cell<(u32, u32)>,
    /// The run log.
    pub notes: RefCell<Vec<(String, u32)>>,
}

impl Pretend {
    pub fn new() -> Self {
        Self {
            memory: RefCell::new(vec![0; 4 << 20]),
            next: Cell::new(FROM),
            error: Cell::new(0),
            script: Box::new(|_, _, _| 0),
            file: RefCell::default(),
            input: RefCell::default(),
            shown: RefCell::default(),
            voices: RefCell::default(),
            clock: Cell::new(1000),
            reels: Cell::new(0),
            kept: RefCell::default(),
            read: Cell::new(0),
            opened: Cell::new(0),
            desk: RefCell::default(),
            texels: RefCell::default(),
            frames: RefCell::default(),
            glass: RefCell::new(vec![0; 480 * 640]),
            over: RefCell::new(vec![0; 480 * 640]),
            fronts: RefCell::default(),
            solid: Cell::new((0x40_0000, 0x10_0000)),
            notes: RefCell::default(),
        }
    }

    pub fn room(&self, len: u32) -> u32 {
        let at = self.next.get();
        self.next.set(at + len.next_multiple_of(8) + 8);
        at
    }

    /// `b` somewhere in its memory.
    pub fn put(&self, b: &[u8]) -> u32 {
        let at = self.room(b.len() as u32);
        self.write(at, b);
        at
    }

    pub fn write_words(&self, at: u32, w: &[u32]) {
        let b: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.write(at, &b);
    }

    /// A string, its end after it.
    pub fn text(&self, s: &str) -> u32 {
        self.put(&[s.as_bytes(), &[0]].concat())
    }

    /// A wide string, its end after it.
    pub fn wide(&self, s: &str) -> u32 {
        let b: Vec<u8> = s
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        self.put(&b)
    }

    pub fn word(&self, at: u32) -> u32 {
        let mut b = [0; 4];
        self.read(at, &mut b);
        u32::from_le_bytes(b)
    }

    /// `name` of `dll`, called as the program would.
    pub fn ask(&self, dll: Dll, name: &str, a: &[u32]) -> u64 {
        let which = find(dll, Key::Name(name.as_bytes())).expect(name);
        let args: Vec<u8> = a.iter().flat_map(|w| w.to_le_bytes()).collect();
        answer(self, which, self.put(&args))
    }

    /// The same of `coredll`, its first word.
    pub fn core(&self, name: &str, a: &[u32]) -> u32 {
        self.ask(Dll::Coredll, name, a) as u32
    }
}

impl Machine for Pretend {
    fn read(&self, at: u32, to: &mut [u8]) {
        let from = (at - FROM) as usize;
        to.copy_from_slice(&self.memory.borrow()[from..from + to.len()]);
    }
    fn write(&self, at: u32, b: &[u8]) {
        let to = (at - FROM) as usize;
        self.memory.borrow_mut()[to..to + b.len()].copy_from_slice(b);
    }
    fn bytes(&self, at: u32, len: usize, f: &mut dyn FnMut(&mut [u8])) {
        let to = (at - FROM) as usize;
        f(&mut self.memory.borrow_mut()[to..to + len]);
    }
    fn call(&self, f: u32, a: [u32; 4]) -> u32 {
        (self.script)(self, f, a)
    }
    fn system(&self, which: Sys, a: [u32; 4]) -> u32 {
        match which {
            Sys::Malloc => self.room(a[0]),
            Sys::Free => 0,
            Sys::Set => {
                self.write(a[0], &vec![a[1] as u8; a[2] as usize]);
                a[0]
            }
            Sys::Move => {
                let mut b = vec![0; a[2] as usize];
                self.read(a[1], &mut b);
                self.write(a[0], &b);
                a[0]
            }
            Sys::Clock => self.clock.get(),
            Sys::LocalTime => {
                // 1970-01-01, a Thursday
                let t = [1970u16, 1, 4, 1, 0, 0, 0, 0];
                self.write(a[0], &t.map(u16::to_le_bytes).concat());
                0
            }
            Sys::OwnPath => {
                let own = b"\\Game\\game.exe\0";
                for (k, &c) in own.iter().enumerate() {
                    self.write(a[1] + 2 * k as u32, &[c, 0]);
                }
                own.len() as u32 - 1
            }
            Sys::OpenFile => {
                self.opened.set(self.opened.get() + 1);
                self.read.set(0);
                let mut how = [0];
                self.read(a[1], &mut how);
                if how == *b"w" {
                    self.kept.borrow_mut().clear();
                }
                u32::from(how == *b"w" || !self.kept.borrow().is_empty())
            }
            Sys::ReadFile => {
                let kept = self.kept.borrow();
                let from = &kept[self.read.get()..];
                let n = from.len().min(a[2] as usize);
                self.write(a[0], &from[..n]);
                self.read.set(self.read.get() + n);
                n as u32
            }
            Sys::WriteFile => {
                let mut b = vec![0; a[2] as usize];
                self.read(a[0], &mut b);
                self.kept.borrow_mut().extend(b);
                a[2]
            }
            Sys::CloseFile => 0,
            Sys::Lower => (a[0] as u8).to_ascii_lowercase().into(),
            Sys::Event => (self.script)(self, a[0], [a[1], 0, 0, 0]),
            Sys::Fgetc => {
                let mut f = self.file.borrow_mut();
                if f.is_empty() {
                    u32::MAX
                } else {
                    u32::from(f.remove(0))
                }
            }
            Sys::Fseek => {
                assert_eq!(a[1..3], [u32::MAX, 1], "one byte back, from here");
                0
            }
            _ => panic!("{which:?}"),
        }
    }
    fn error(&self, e: u32) {
        self.error.set(e);
    }
    fn exit(&self, code: u32) -> ! {
        panic!("the program ended: {code}")
    }
    fn numbered(&self, n: u32) -> Option<usize> {
        Some(n.checked_sub(0x100)? as usize).filter(|&k| k < 4)
    }
    fn number_of(&self, place: usize) -> Option<u32> {
        Some(place as u32 + 0x100)
    }
    fn thread(&self) -> usize {
        0
    }
    fn desk(&self) -> super::desk::Held<'_> {
        self.desk.borrow_mut()
    }
    fn wake(&self, _: usize) {}
    fn nap(&self, ms: u32) {
        self.clock.set(self.clock.get() + ms);
        assert!(self.clock.get() < 100_000, "it sleeps for ever");
    }
    fn input(&self) -> Option<Input> {
        self.input.borrow_mut().pop_front()
    }
    fn screen(&self) -> (i32, i32) {
        (240, 320)
    }
    fn voice(&self, _rate: u32, channels: u32) -> Option<u32> {
        let mut v = self.voices.borrow_mut();
        v.push(Said {
            channels: channels as usize,
            room: 1000,
            ..Said::default()
        });
        Some(v.len() as u32 - 1)
    }
    fn voice_end(&self, v: u32) {
        self.voices.borrow_mut()[v as usize].over = true;
    }
    fn voice_loud(&self, v: u32, loud: u32) {
        self.voices.borrow_mut()[v as usize].loud = loud;
    }
    fn voice_hold(&self, v: u32, still: bool) {
        self.voices.borrow_mut()[v as usize].still = still;
    }
    fn heard(&self, v: u32) -> Heard {
        let v = &self.voices.borrow()[v as usize];
        Heard {
            room: v.room,
            played: v.played,
        }
    }
    fn say(&self, v: u32, samples: &[i16]) {
        let v = &mut self.voices.borrow_mut()[v as usize];
        assert!(!v.over, "said to one that ended");
        v.room = v
            .room
            .checked_sub((samples.len() / v.channels) as u32)
            .expect("more than its room");
        v.samples.extend(samples);
    }
    fn mix(&self) -> u32 {
        5
    }
    fn keep_going(&self) -> bool {
        true
    }
    fn solid(&self) -> Option<(u32, u32)> {
        Some(self.solid.get())
    }
    fn texels(&self, at: u32, texels: &[u16]) {
        self.texels.borrow_mut().push((at, texels.to_vec()));
    }
    fn texels_back(&self, at: u32, to: &mut [u16]) {
        for (from, t) in &*self.texels.borrow() {
            for (k, v) in t.iter().enumerate() {
                let place = (from + 2 * k as u32)
                    .checked_sub(at)
                    .map(|b| b as usize / 2);
                if let Some(to) = place.and_then(|p| to.get_mut(p)) {
                    *to = *v;
                }
            }
        }
    }
    fn frame(&self, words: &[u32]) {
        self.frames.borrow_mut().push(words.to_vec());
    }
    fn drawn(&self) {}
    fn glass(&self, y: usize, to: &mut [u16]) {
        to.copy_from_slice(&self.glass.borrow()[y * 480..][..480]);
    }
    fn over(&self, y: usize, row: &[u16]) {
        self.over.borrow_mut()[y * 480..][..480].copy_from_slice(row);
    }
    fn front(&self, on: bool) {
        self.fronts.borrow_mut().push(on);
    }
    fn note(&self, what: &str, n: u32) {
        self.notes.borrow_mut().push((what.into(), n));
    }
    fn taping(&self) -> bool {
        self.desk.borrow().tape.is_some()
    }
    fn reel(&self) {
        self.reels.set(self.reels.get() + 1);
    }
    fn show(&self, _: Screen, part: Rect) {
        self.shown.borrow_mut().push(part);
    }
}
