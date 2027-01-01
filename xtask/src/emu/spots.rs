//! Where the Music app draws its keys, for the scripts that tap them: apart
//! from the radio's own script, which LegacySync's server keeps to Windows.

use rp_app::Program as _;
use rp_app_music::{MusicApp, Spot, Tab, Target};

/// Spotify's songs: name, artist, album, length (ms).
pub(super) const SONGS: [(&str, &str, &str, u32); 3] = [
    ("Glass Harbor", "The Low Lamps", "Night Ferry", 201_000),
    ("Paper Moons", "The Low Lamps", "Night Ferry", 187_000),
    ("Slow Signal", "Ada Reeve", "Long Wave", 224_000),
];

/// The songs as LegacySync's library page has them.
pub(super) fn songs() -> String {
    let mut t = format!("T\t{}\t0\n", SONGS.len());
    for (k, (name, by, album, ms)) in SONGS.iter().enumerate() {
        t += &format!(
            "S\tspotify:track:t{k}\t{name}\t{by}\t{album}\t{ms}\thttps://covers.test/{k}\n"
        );
    }
    t
}

/// Where the Music app draws `t`, on its Now Playing or its Radio page.
pub(super) fn place(t: Target, radio: bool) -> Result<rp_app::Rect, String> {
    let mut m = MusicApp::new(rp_app::system::System::DEFAULT);
    if matches!(t, Target::Cloud(_) | Target::CloudList(_)) {
        // (Spotify's songs; its lists stand on the Lists page)
        m.show_spotify(rp_app_music::cloud::List::Songs, b"", songs().as_bytes());
        if matches!(t, Target::CloudList(_)) {
            m.show_music_app(Tab::Lists, b"0|Blue Hour 1|Northwind|Blue Hour|1|60\n", b"");
        }
    } else if radio {
        m.show_music_tuner(
            b"T\t6\t0\t6\t\nZ\thttp://a\tA\tLo-fi\t128K\t1\tradio:a\n",
            0,
            &[],
        );
    } else {
        m.show_music_app(
            Tab::Now,
            b"0|Blue Hour 1|Northwind|Blue Hour|1|60\n",
            b"P 0 4 60 0 0 0 153\nQ 0 0\n",
        );
        // (its key is there only for a song that has them)
        if matches!(t, Target::Lyrics) {
            m.show_music_lyrics(
                b"Blue Hour 1\nNorthwind\nBlue Hour\n0 - -\n",
                b"[00:01.00]one\n[00:02.00]two\n",
                false,
            );
        }
    }
    spot_in(m, t).map_err(|e| format!("radio: {e}"))
}

/// Where `m` draws `t`.
pub(super) fn spot_in(mut m: MusicApp, t: Target) -> Result<rp_app::Rect, String> {
    // (the deck's pieces as the card gives them: without them the page
    // waits, its keys not drawn)
    let mut cx = crate::app_mockups::mock_ctx();
    let words = rp_draw::pics::Pics::words(&rp_app::kit::PIC_CLASSES);
    let store: &'static mut [u32] = Box::leak(vec![0; words].into_boxed_slice());
    cx.pics = Some(Box::leak(Box::new(rp_draw::pics::Pics::new(
        store,
        &rp_app::kit::PIC_CLASSES,
    ))));
    let files: &'static [crate::usb::CardFile] =
        Box::leak(crate::music_mockups::card_files().into_boxed_slice());
    m.show_deck_art(&cx, &|stem| {
        let f = files.iter().find(|f| f.1.as_bytes() == stem);
        f.map_or(&[][..], |f| f.0.as_slice())
    });
    m.draw(&mut Box::new(rp_draw::Frame::new()), &cx);
    m.spot(Spot::Music(t))
        .ok_or_else(|| format!("the Music app drew no {t:?}"))
}
