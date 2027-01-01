//! What COPY, MOVE, RENAME, DELETE and NEW do: which things, where to, and
//! the questions that get it done one thing at a time (ADR-0045 rules 12 to
//! 16; [`rp_app::door::Edit`]). The shell does it; this keeps the list.
//!
//! Rule 0. Windows Mobile put a box over the program till a copy ended, and
//! asked about each name taken. Here the page stays in use: its lists are
//! asked for before the next piece of the copy, a taken name gets a number,
//! and one key stops it. What is picked is kept by its tickets, so walking
//! off to another folder loses nothing.

use crate::say;
use rp_app::Text;
use rp_app::door::{Change, Edit, Far, Mark, NAME_PIECE, PERMIT, Part, TICKET, Ticket};

/// Things in one go, at most (a folder is one, whatever it holds).
pub const MOST: usize = 512;
/// A new name's bytes, at most.
pub const NAME: usize = 120;

/// What is to be done.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(missing_docs)] // (the keys, by their words)
pub enum Kind {
    Copy,
    Move,
    Rename,
    New,
    Delete,
}

/// Where it stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Nothing to do.
    Idle,
    /// Copy, Move: picked, and being carried to a folder.
    Carry,
    /// Rename, New: a name being typed.
    Naming,
    /// Delete: counted.
    Count,
    /// Delete: the shell asks the owner, over the page.
    Sure,
    /// Being done.
    Run,
    /// Stopped, and being put back as it was.
    Stop,
}

/// What the next question is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turn {
    To,
    From,
    Name(u8),
    Item,
    Go,
    Step,
}

/// How a piece ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// There is more to ask.
    More,
    /// All of it is done.
    Done,
    /// It ended before its end: why, in words.
    Failed(&'static [u8]),
}

/// The change under way.
pub struct Work {
    /// Where it stands.
    pub stage: Stage,
    /// What is done.
    pub kind: Kind,
    items: [Ticket; MOST],
    permits: [[u8; PERMIT]; MOST],
    n: usize,
    i: usize,
    turn: Turn,
    /// The folder they lie in.
    pub from: Option<Ticket>,
    /// The folder they go to.
    pub to: Option<Ticket>,
    /// The name being typed.
    pub name: [u8; NAME],
    /// Its bytes.
    pub name_n: usize,
    far: Far,
    /// The bytes of the files picked, as far as known.
    pub bytes: u64,
}

impl Work {
    /// Nothing to do, made in `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(
            slot,
            Self {
                stage: Stage::Idle,
                kind: Kind::Copy,
                items: [Ticket([0; TICKET]); MOST],
                permits: [[0; PERMIT]; MOST],
                n: 0,
                i: 0,
                turn: Turn::Item,
                from: None,
                to: None,
                name: [0; NAME],
                name_n: 0,
                far: Far {
                    part: Part::Done,
                    files: 0,
                    folders: 0,
                    bytes: 0,
                    total: 0,
                    permit: [0; PERMIT],
                },
                bytes: 0,
            }
        )
    }

    /// `kind` begun for `items`, lying in `from`; `false`: too many.
    pub fn pick(
        &mut self,
        kind: Kind,
        from: Ticket,
        items: impl Iterator<Item = Ticket>,
        bytes: u64,
    ) -> bool {
        self.n = 0;
        for t in items {
            let Some(room) = self.items.get_mut(self.n) else {
                self.stage = Stage::Idle;
                return false;
            };
            *room = t;
            self.n += 1;
        }
        self.kind = kind;
        self.from = Some(from);
        self.to = None;
        self.bytes = bytes;
        self.i = 0;
        self.turn = Turn::Item;
        self.far = Far::default();
        self.stage = match kind {
            Kind::Copy | Kind::Move => Stage::Carry,
            Kind::Rename | Kind::New => Stage::Naming,
            Kind::Delete => Stage::Count,
        };
        true
    }

    /// How many things.
    pub const fn count(&self) -> usize {
        self.n
    }

    /// What was carried is put down in `to`.
    pub fn put(&mut self, to: Ticket) {
        self.to = Some(to);
        (self.stage, self.turn, self.i) = (Stage::Run, Turn::To, 0);
    }

    /// The name typed: done with it.
    pub fn call(&mut self) {
        self.to = self.from;
        (self.stage, self.i) = (Stage::Run, 0);
        self.turn = if self.kind == Kind::New {
            Turn::To
        } else {
            Turn::From
        };
    }

    /// Given up, before it began or on its way.
    pub fn stop(&mut self) {
        self.stage = match self.stage {
            Stage::Run | Stage::Count | Stage::Sure | Stage::Stop => Stage::Stop,
            _ => Stage::Idle,
        };
        self.turn = Turn::Go;
    }

    /// What it is at: the page is drawn at once when this is another.
    pub const fn part(&self) -> (Stage, Part) {
        (self.stage, self.far.part)
    }

    /// Whether it asks anything now.
    pub const fn asks(&self) -> bool {
        matches!(
            self.stage,
            Stage::Run | Stage::Count | Stage::Sure | Stage::Stop
        )
    }

    /// The next question.
    pub fn ask(&self) -> Option<Edit> {
        if !self.asks() {
            return None;
        }
        if self.stage == Stage::Stop {
            return Some(if self.turn == Turn::Step {
                Edit::Step
            } else {
                Edit::Stop
            });
        }
        Some(match self.turn {
            Turn::To => Edit::Mark(Mark::To, self.to?),
            Turn::From => Edit::Mark(Mark::From, self.from?),
            Turn::Name(k) => {
                let at = usize::from(k) * NAME_PIECE;
                let end = (at + NAME_PIECE).min(self.name_n);
                Edit::Name(k == 0, Text::of(self.name.get(at..end)?))
            }
            Turn::Item => Edit::Mark(Mark::Item, *self.items.get(self.i)?),
            Turn::Go => Edit::Go(match self.kind {
                Kind::Copy => Change::Copy,
                Kind::Move => Change::Move,
                Kind::Rename => Change::Rename,
                Kind::New => Change::Folder,
                Kind::Delete if self.stage == Stage::Count => Change::Weigh,
                Kind::Delete if self.stage == Stage::Sure => Change::Ask,
                Kind::Delete => Change::Delete(*self.permits.get(self.i)?),
            }),
            Turn::Step => Edit::Step,
        })
    }

    /// The answer to it.
    pub fn answered(&mut self, ok: bool, body: &[u8]) -> End {
        let far = Far::of(body).filter(|_| ok);
        if self.stage == Stage::Stop {
            // (it goes on till the shell says it is stopped)
            if far.is_some_and(|f| f.part != Part::Done) {
                self.turn = Turn::Step;
                return End::More;
            }
            self.stage = Stage::Idle;
            if far.is_some() {
                // (between two things: nothing was half done)
                return End::Failed(b"Stopped: what was done stays");
            }
            return End::Failed(if body == b"a part of the copy is still there" {
                b"Stopped, but a part of it is still there"
            } else if self.kind == Kind::Delete {
                b"Stopped: what is left stays"
            } else {
                b"Stopped: the last one was taken back"
            });
        }
        let Some(far) = far else {
            self.stage = Stage::Idle;
            return End::Failed(why(body));
        };
        self.turn = match self.turn {
            Turn::To if self.kind == Kind::Move => Turn::From,
            Turn::To if self.kind == Kind::New => Turn::Name(0),
            Turn::To => Turn::Item,
            Turn::From if self.kind == Kind::Rename => Turn::Name(0),
            Turn::From => Turn::Item,
            Turn::Name(k) if (usize::from(k) + 1) * NAME_PIECE < self.name_n => Turn::Name(k + 1),
            Turn::Name(_) if self.kind == Kind::New => Turn::Go,
            Turn::Name(_) => Turn::Item,
            Turn::Item => Turn::Go,
            Turn::Go | Turn::Step => {
                self.far = far;
                if far.part != Part::Done {
                    self.turn = Turn::Step;
                    return End::More;
                }
                return self.one_done(far);
            }
        };
        End::More
    }

    fn one_done(&mut self, far: Far) -> End {
        if self.stage == Stage::Sure {
            // (yes: each in its turn)
            (self.stage, self.turn, self.i) = (Stage::Run, Turn::Item, 0);
            self.far = Far::default();
            return End::More;
        }
        if self.stage == Stage::Count {
            self.permits[self.i] = far.permit;
        }
        self.i += 1;
        self.turn = Turn::Item;
        if self.i < self.n {
            return End::More;
        }
        if self.stage == Stage::Count {
            (self.stage, self.turn) = (Stage::Sure, Turn::Go);
            End::More
        } else {
            self.stage = Stage::Idle;
            End::Done
        }
    }

    /// How much of the thing on its way is copied, of 1000.
    pub fn share(&self) -> u16 {
        let f = &self.far;
        if f.total == 0 {
            return 0;
        }
        (f.bytes.min(f.total).saturating_mul(1000) / f.total) as u16
    }

    /// What it is at, for the line under the title.
    pub fn words(&self) -> Text<64> {
        let mut t = Text::EMPTY;
        let things = |t: &mut Text<64>, n: usize| {
            say::number(t, n as u64);
            t.push(if n == 1 { b" item" } else { b" items" });
        };
        match self.stage {
            Stage::Idle => {}
            Stage::Carry => {
                things(&mut t, self.n);
                t.push(b": go to a folder, then tap ");
                t.push(if self.kind == Kind::Move {
                    b"MOVE HERE"
                } else {
                    b"COPY HERE"
                });
            }
            Stage::Naming => t.push(if self.kind == Kind::New {
                b"A name for the new folder"
            } else {
                b"The new name"
            }),
            Stage::Count => t.push(b"Counting what is to go"),
            Stage::Sure => t.push(b"Delete them?"),
            Stage::Stop => t.push(b"Stopping"),
            Stage::Run => {
                t.push(match (self.far.part, self.kind) {
                    (Part::Checking, _) => b"Checking the copy",
                    (Part::Undoing, _) => b"Taking the last one back",
                    (_, Kind::Copy) => b"Copying",
                    (_, Kind::Move) => b"Moving",
                    (_, Kind::Delete) => b"Deleting",
                    (_, Kind::Rename) => b"Renaming",
                    (_, Kind::New) => b"Making the folder",
                });
                if self.n > 1 {
                    t.push(b" ");
                    say::number(&mut t, self.i as u64 + 1);
                    t.push(b" of ");
                    say::number(&mut t, self.n as u64);
                }
                if self.far.total > 0 {
                    t.push(b", ");
                    say::number(&mut t, u64::from(self.share() / 10));
                    t.push(b"%");
                }
            }
        }
        t
    }

    /// What was done, once it is.
    pub fn told(&self) -> Text<64> {
        let mut t = Text::of(match self.kind {
            Kind::Copy => b"Copied",
            Kind::Move => b"Moved",
            Kind::Delete => b"Deleted",
            Kind::Rename => return Text::of(b"Renamed"),
            Kind::New => return Text::of(b"The folder is made"),
        });
        t.push(b" ");
        say::number(&mut t, self.n as u64);
        t.push(if self.n == 1 { b" item" } else { b" items" });
        if self.kind == Kind::Copy {
            t.push(b", read back and right");
        }
        t
    }
}

/// The shell's reason in the page's words.
fn why(no: &[u8]) -> &'static [u8] {
    match no {
        b"that name is taken" => b"Something there has that name already",
        b"no room on the card" => b"There isn't room for it on that card",
        b"a name can't have that in it" => b"A name can't have \\ / : * ? \" < > | in it",
        b"a folder can't go into itself" => b"A folder can't go into itself",
        b"too many folders in folders" => b"Too many folders in folders to do that",
        b"the card didn't keep the copy" => b"The card didn't keep the copy: nothing changed",
        b"the original changed: it is kept" => b"The original changed, so it was kept",
        b"RetroPane's own file" => b"RetroPane needs that: it stays as it is",
        b"it is there already" => b"It is in that folder already",
        b"the file is too big for that card" => b"That card can't hold so big a file",
        b"a part of the copy is still there" => b"It failed, and a part of it is still there",
        b"changed" => b"That changed: the list is read again",
        b"kept" => b"Nothing was deleted",
        b"writing is off" => crate::NO_WRITING,
        _ => b"The card failed: look at both folders",
    }
}
