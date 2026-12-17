//! What LegacySync's window shows and what its buttons do (R786, K12):
//! each part of the PC's side as one row, its state in plain words, its
//! lamp, and the one thing to press when something is missing.
//!
//! Iterate, don't imitate (rule 0): ActiveSync's window showed a log of
//! what it had done and left the owner to work out what was wrong. Here
//! every part says what it needs next, in the order it is needed, and the
//! window is a drawing of [`rows`] alone: no state of its own to go stale,
//! and every case tested with no window.

/// Soloist, Spotify's own player for this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Soloist {
    /// Never run here.
    Missing,
    /// Not running now.
    Stopped,
    /// Running.
    Running,
}

/// What is known this moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The X51v's connection: seconds since it last asked for anything.
    pub heard: Option<u64>,
    /// The Spotify app's id is kept (given once).
    pub app: bool,
    /// The sign-in's days left.
    pub days: Option<u64>,
    /// Soloist.
    pub soloist: Soloist,
    /// What plays: the song and its artist.
    pub playing: Option<(String, String)>,
    /// The X51v finds this PC away from home too.
    pub away: bool,
    /// Its card is in this PC.
    pub card: bool,
    /// Recordings made into videos, in all.
    pub videos: usize,
}

/// A row's lamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    /// Working.
    On,
    /// Fine, nothing going on.
    Ready,
    /// Needs the owner.
    Needs,
}

/// What a row's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Opens Spotify's sign-in in the browser.
    SignIn,
    /// Asks for the Spotify app's id first, then signs in.
    AppId,
    /// Starts Soloist.
    StartSoloist,
    /// Opens Spotify's page for it.
    GetSoloist,
    /// Opens the folder of videos.
    Videos,
}

impl Do {
    /// The button's words.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::SignIn | Self::AppId => "Sign in",
            Self::StartSoloist => "Start",
            Self::GetSoloist => "Get it",
            Self::Videos => "Open folder",
        }
    }
}

/// One part of the PC's side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Its name.
    pub name: &'static str,
    /// Its state, in words.
    pub said: String,
    /// Its lamp.
    pub lamp: Lamp,
    /// Its button.
    pub button: Option<Do>,
}

/// Heard from within this many seconds, the X51v is connected (it asks
/// what plays once a second while Music is open).
pub const CONNECTED: u64 = 5;
/// The sign-in asked for again this many days before it ends.
pub const SOON: u64 = 14;

fn ago(s: u64) -> String {
    let (n, unit) = match s {
        0..60 => return "moments ago".into(),
        60..3_600 => (s / 60, "minute"),
        3_600..86_400 => (s / 3_600, "hour"),
        _ => (s / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// The window's rows.
#[must_use]
pub fn rows(s: &Seen) -> [Row; 4] {
    let x51v = match s.heard {
        Some(t) if t <= CONNECTED => ("Connected".into(), Lamp::On),
        Some(t) => (format!("Last here {}", ago(t)), Lamp::Ready),
        None if s.away => ("Waiting, at home or away".into(), Lamp::Ready),
        None => ("Waiting on your home Wi-Fi".into(), Lamp::Ready),
    };
    let (library, lamp, button) = match s.days {
        Some(0) => ("Sign-in ended".into(), Lamp::Needs, Some(Do::SignIn)),
        Some(d) if d <= SOON => (
            format!(
                "Sign in again within {d} day{}",
                if d == 1 { "" } else { "s" }
            ),
            Lamp::Needs,
            Some(Do::SignIn),
        ),
        Some(_) => ("Signed in".into(), Lamp::On, None),
        None => (
            "Not signed in".into(),
            Lamp::Needs,
            Some(if s.app { Do::SignIn } else { Do::AppId }),
        ),
    };
    let sound = match (s.soloist, &s.playing) {
        (Soloist::Missing, _) => (
            "Needs Spotify Soloist on this PC".into(),
            Lamp::Needs,
            Some(Do::GetSoloist),
        ),
        (Soloist::Stopped, _) => (
            "Soloist isn't running".into(),
            Lamp::Needs,
            Some(Do::StartSoloist),
        ),
        (Soloist::Running, Some((song, by))) if by.is_empty() => {
            (format!("Playing {song}"), Lamp::On, None)
        }
        (Soloist::Running, Some((song, by))) => (format!("Playing {song} by {by}"), Lamp::On, None),
        (Soloist::Running, None) => ("Ready".into(), Lamp::Ready, None),
    };
    let videos = match s.videos {
        0 => "None yet".into(),
        1 => "1 video".into(),
        n => format!("{n} videos"),
    };
    [
        Row {
            name: "X51v",
            said: x51v.0,
            lamp: x51v.1,
            button: None,
        },
        Row {
            name: "Spotify library",
            said: library,
            lamp,
            button,
        },
        Row {
            name: "Spotify sound",
            said: sound.0,
            lamp: sound.1,
            button: sound.2,
        },
        Row {
            name: "Screen recordings",
            said: if s.card {
                format!("Card here, {videos}")
            } else {
                videos
            },
            lamp: if s.card { Lamp::On } else { Lamp::Ready },
            button: (s.videos > 0).then_some(Do::Videos),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_pc() -> Seen {
        Seen {
            heard: None,
            app: false,
            days: None,
            soloist: Soloist::Missing,
            playing: None,
            away: false,
            card: false,
            videos: 0,
        }
    }

    /// A PC just set up: each part says what it needs, with its button.
    #[test]
    fn a_new_pc_says_what_each_part_needs() {
        let r = rows(&new_pc());
        assert_eq!(r[0].said, "Waiting on your home Wi-Fi");
        assert_eq!(r[1].button, Some(Do::AppId));
        assert_eq!(r[2].button, Some(Do::GetSoloist));
        assert_eq!((r[3].said.as_str(), r[3].button), ("None yet", None));
        assert_eq!(r[1].lamp, Lamp::Needs);
        // the id known, the same button goes straight to the browser
        let s = Seen {
            app: true,
            ..new_pc()
        };
        assert_eq!(rows(&s)[1].button, Some(Do::SignIn));
    }

    /// All set up and playing: nothing asked of the owner.
    #[test]
    fn a_working_pc_asks_for_nothing() {
        let s = Seen {
            heard: Some(1),
            app: true,
            days: Some(150),
            soloist: Soloist::Running,
            playing: Some(("A song".into(), "A band".into())),
            away: true,
            card: false,
            videos: 3,
        };
        let r = rows(&s);
        assert!(r.iter().all(|r| r.lamp != Lamp::Needs));
        assert_eq!(r[0].said, "Connected");
        assert_eq!(r[2].said, "Playing A song by A band");
        assert_eq!(r[3].said, "3 videos");
    }

    /// The edges: the last second counted as connected, the sign-in's last
    /// days and its end, one of a thing.
    #[test]
    fn the_edges_read_right() {
        let at = |heard| {
            rows(&Seen {
                heard: Some(heard),
                ..new_pc()
            })[0]
                .said
                .clone()
        };
        assert_eq!(at(CONNECTED), "Connected");
        assert_eq!(at(CONNECTED + 1), "Last here moments ago");
        assert_eq!(at(60), "Last here 1 minute ago");
        assert_eq!(at(7_300), "Last here 2 hours ago");
        assert_eq!(at(86_400), "Last here 1 day ago");
        let days = |d| {
            rows(&Seen {
                days: Some(d),
                app: true,
                ..new_pc()
            })[1]
                .clone()
        };
        assert_eq!(days(SOON + 1).button, None);
        assert_eq!(days(SOON).button, Some(Do::SignIn));
        assert_eq!(days(1).said, "Sign in again within 1 day");
        assert_eq!(days(0).said, "Sign-in ended");
        let s = Seen {
            card: true,
            videos: 1,
            ..new_pc()
        };
        assert_eq!(rows(&s)[3].said, "Card here, 1 video");
    }
}
