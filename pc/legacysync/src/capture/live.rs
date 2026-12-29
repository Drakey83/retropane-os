//! The X51v's screen as it comes (R827): the recorder's stream
//! (`rp_capture`) played through the same renderers as a recording is, but
//! read a piece at a time, with nothing further on to look ahead at. What a
//! frame lacked is drawn again when it comes; the stream's own clock goes
//! on between pieces, so a fade ends though nothing more is said.

use std::collections::BTreeMap;
use std::time::Instant;

use rp_capture::event::{self, WALL_LAST, WALL_PACKED, WALL_SQUEEZED};
use rp_capture::player::{Item, PicData, Player, unsqueeze};
use rp_draw::{Frame, pics::Pic, pics::Pics};

use super::{Fade, Replay, held_pic, make_room, map_from_card, ring};

/// The most page bands kept for a picture they lack.
const BANDS: usize = 512;

/// One stream, played as it comes.
pub struct Show {
    pics: &'static Pics<'static>,
    player: Player<'static>,
    /// What of a record has come; whether the stream's first bytes have.
    got: Vec<u8>,
    begun: bool,
    wall: Vec<u8>,
    screen: Option<Replay>,
    map: BTreeMap<u32, Pic>,
    used: BTreeMap<u32, u64>,
    frames: u64,
    frame: Frame,
    /// Where the next frame goes, if not the screen.
    target: Option<(u8, Vec<u8>)>,
    fade: Option<Fade>,
    /// The screen's last frame, if it lacked a picture.
    lacks: Option<Vec<u8>>,
    /// Page bands that did: where they go, and they.
    bands: Vec<(Vec<u8>, Vec<u8>)>,
    /// The faces' pixels, and the cards that wait for theirs.
    held: BTreeMap<u16, ring::Held>,
    faces: BTreeMap<u16, u8>,
    /// The stream's time last said, and when that was.
    at: (u64, Instant),
    shown: Option<Vec<u8>>,
}

impl Show {
    /// A stream at its first byte, its pictures kept in `pics`.
    #[must_use]
    pub fn new(pics: &'static Pics<'static>) -> Self {
        pics.clear();
        let mut player = Player::live();
        player.maker = Some(Box::new(map_from_card));
        Self {
            pics,
            player,
            got: Vec::new(),
            begun: false,
            wall: Vec::new(),
            screen: None,
            map: BTreeMap::new(),
            used: BTreeMap::new(),
            frames: 0,
            frame: Frame::new(),
            target: None,
            fade: None,
            lacks: None,
            bands: Vec::new(),
            held: BTreeMap::new(),
            faces: BTreeMap::new(),
            at: (0, Instant::now()),
            shown: None,
        }
    }

    /// The screen as it is now, if it changed since this was last asked: RGB,
    /// 480 x 640.
    pub fn take(&mut self) -> Option<Vec<u8>> {
        self.shown.take()
    }

    /// The stream's next bytes.
    ///
    /// # Errors
    /// They are no stream of this LegacySync's X51v.
    pub fn feed(&mut self, b: &[u8]) -> Result<(), String> {
        self.got.extend_from_slice(b);
        let mut at = 0;
        if !self.begun {
            let Some(m) = self.got.get(..8) else {
                return Ok(());
            };
            if m != rp_capture::MAGIC {
                return Err("another kind of screen: the X51v's system and LegacySync are not of the same time".into());
            }
            (self.begun, at) = (true, 8);
        }
        let got = std::mem::take(&mut self.got);
        while let Some((n, item)) = (self.player)
            .take(&got[at..])
            .map_err(|e| format!("the X51v's screen: {e:?}"))?
        {
            if let Some(i) = item {
                self.item(i)?;
            }
            at += n;
        }
        self.got = got[at..].to_vec();
        Ok(())
    }

    /// Nothing came for a while: what goes on by itself does.
    pub fn idle(&mut self) {
        let t = self.at.0 + self.at.1.elapsed().as_millis() as u64;
        self.by_itself(t);
    }

    /// The fade's and an opening's steps up to `t`.
    fn by_itself(&mut self, t: u64) {
        let shown = &mut self.shown;
        let mut each = |_, s| *shown = Some(s);
        if let Some(f) = self.fade.as_mut()
            && f.steps(t, &mut each)
        {
            self.fade = None;
        }
        if let Some(s) = self.screen.as_mut() {
            s.depth_steps(t, &mut each);
        }
    }

    fn item(&mut self, i: Item<'_>) -> Result<(), String> {
        if let Item::Frame { t } | Item::Event { t, .. } | Item::End { t } = i {
            self.by_itself(t);
            self.at = (t, Instant::now());
        }
        match i {
            Item::Pic { key } => self.pic(key),
            Item::Event { kind, data, .. } => self.event(kind, data),
            Item::Frame { t } => {
                self.drawn(t);
                Ok(())
            }
            Item::Header { .. } | Item::End { .. } => Ok(()),
        }
    }

    /// A picture is whole: kept, and what lacked one drawn again.
    fn pic(&mut self, key: u32) -> Result<(), String> {
        let d: &PicData = self.player.pic(key).ok_or("a picture lost")?;
        if let Some(old) = self.map.remove(&key) {
            self.pics.free(old);
        }
        let h = match self.pics.alloc(d.w, d.h) {
            Some(h) => h,
            None => make_room(self.pics, &mut self.map, &self.used, d.w, d.h)
                .ok_or_else(|| format!("no room for a {} x {} picture", d.w, d.h))?,
        };
        self.pics.write(h, |w| {
            let n = w.len().min(d.words.len());
            w[..n].copy_from_slice(&d.words[..n]);
        });
        self.map.insert(key, h);
        for (to, body) in std::mem::take(&mut self.bands) {
            if self.made(&body)
                && let Some(s) = self.screen.as_mut()
            {
                s.page_band(&to, &self.frame);
            } else {
                self.bands.push((to, body));
            }
        }
        if let Some(s) = self.screen.as_ref()
            && !self.bands.is_empty()
        {
            self.shown = Some(s.shown());
        }
        // (nothing newer on the screen: a newer frame took its place)
        if let Some(body) = self.lacks.take() {
            let whole = self.made(&body);
            if let Some(s) = self.screen.as_mut() {
                self.shown = Some(s.draw(&mut self.frame, self.at.0));
            }
            self.lacks = (!whole).then_some(body);
        }
        Ok(())
    }

    /// `body` made into [`Self::frame`]: whether every picture was there.
    fn made(&mut self, body: &[u8]) -> bool {
        let lacks = std::cell::Cell::new(false);
        let used = std::cell::RefCell::new(&mut self.used);
        let (map, n) = (&self.map, self.frames);
        let ok = self.player.again(body, &mut self.frame, &|k| {
            used.borrow_mut().insert(k, n);
            lacks.set(lacks.get() | !map.contains_key(&k));
            held_pic(map, k)
        });
        ok.is_ok() && !lacks.get()
    }

    fn drawn(&mut self, t: u64) {
        self.frames += 1;
        let body = self.player.body().to_vec();
        let whole = self.made(&body);
        let target = self.target.take();
        let Some(s) = self.screen.as_mut() else {
            return;
        };
        match target {
            Some((event::KEPT_NEXT, _)) => s.compose_kept(&self.frame),
            Some((_, d)) => {
                s.page_band(&d, &self.frame);
                // (the same band again: the old one is over)
                self.bands.retain(|b| b.0.get(..3) != d.get(..3));
                if !whole && self.bands.len() < BANDS {
                    self.bands.push((d, body));
                }
            }
            None => {
                // (its layers' steps are the screen's state: once each)
                let layers = (self.frame.cmds()).any(|c| matches!(c, rp_draw::Cmd::Layers { .. }));
                self.lacks = (!whole && !layers).then_some(body);
                let new = s.draw(&mut self.frame, t);
                match self.fade.as_mut() {
                    Some(f) if f.under.is_none() => {
                        self.shown = Some(f.old.clone());
                        f.under = Some((t, new));
                    }
                    _ => {
                        self.fade = None;
                        self.shown = Some(new);
                    }
                }
            }
        }
    }

    fn event(&mut self, kind: u8, d: &[u8]) -> Result<(), String> {
        if kind == event::WALL_PART {
            return self.wall_part(d);
        }
        match kind {
            event::KEPT_NEXT | event::PAGE_BAND => self.target = Some((kind, d.to_vec())),
            event::FACE_PART => {
                let part = ring::face_part(d).ok_or("a face's part damaged")?;
                ring::put_part(&mut self.held, &part);
                if self.held.get(&part.0).is_some_and(ring::Held::whole)
                    && let (Some(card), Some(s)) =
                        (self.faces.remove(&part.0), self.screen.as_mut())
                {
                    s.ring.held(card.into(), self.held.remove(&part.0).as_ref());
                }
            }
            event::FACE_HELD => {
                if let (Some(&[card, a, b]), Some(s)) = (d.first_chunk(), self.screen.as_mut()) {
                    let id = u16::from_le_bytes([a, b]);
                    let px = self.held.get(&id);
                    if px.is_none_or(|p| !p.whole()) {
                        self.faces.retain(|_, c| *c != card);
                        self.faces.insert(id, card);
                    }
                    s.ring.held(card.into(), px);
                }
            }
            event::FADE => {
                self.fade = self.screen.as_ref().map(|s| Fade {
                    old: s.shown(),
                    under: None,
                });
            }
            _ => {
                if let Some(s) = self.screen.as_mut()
                    && s.told(kind, d) == Some(true)
                {
                    self.fade = None;
                    self.shown = Some(s.shown());
                }
            }
        }
        Ok(())
    }

    fn wall_part(&mut self, d: &[u8]) -> Result<(), String> {
        let bad = "the X51v's wallpaper came damaged";
        let (h, part) = d.split_first_chunk::<7>().ok_or(bad)?;
        let at = u32::from_le_bytes([h[1], h[2], h[3], h[4]]) as usize;
        let n = usize::from(u16::from_le_bytes([h[5], h[6]]));
        if at != self.wall.len() || at + n > rp_today::WALLPAPER_BYTES {
            return Err(bad.into());
        }
        if h[0] & WALL_SQUEEZED != 0 {
            self.wall.extend(unsqueeze(part, n).ok_or(bad)?);
        } else {
            self.wall.extend_from_slice(part);
        }
        if h[0] & WALL_LAST == 0 {
            return Ok(());
        }
        let got = std::mem::take(&mut self.wall);
        let mut planes = vec![0; rp_today::WALLPAPER_BYTES];
        if h[0] & WALL_PACKED != 0 {
            // (one that can't be read, its card out: the glass over black)
            if let Err(e) = rp_today::unpack_wallpaper(&got, &mut planes) {
                eprintln!(
                    "legacysync: the X51v's wallpaper ({} bytes) doesn't unpack: {e:?}",
                    got.len()
                );
            }
        } else if got.len() == planes.len() {
            planes = got;
        } else {
            return Err(bad.into());
        }
        self.screen = Some(Replay::new(&planes, self.pics));
        Ok(())
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
