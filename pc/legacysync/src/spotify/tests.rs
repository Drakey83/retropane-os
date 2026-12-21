use super::auth::{base64url, came_back, challenge, percent, sign_in_url, token_of};
use super::json::Json;
use super::library::{Find, List, Row, added, last_page, lines, mine};

#[test]
fn json_reads_what_spotify_sends_and_refuses_the_rest() {
    let j =
        Json::parse(r#" {"a":[1,-2.5e1,true,null],"b":{"c":"x\n\u00e9\ud83d\ude00\/"},"n":7} "#)
            .unwrap();
    assert_eq!(j.list("a").len(), 4);
    assert_eq!(j.list("a")[1], Json::Num(-25.0));
    assert_eq!(j.get("b").unwrap().text("c"), "x\n\u{e9}\u{1F600}/");
    assert_eq!(j.count("n"), 7);
    assert_eq!((j.text("n"), j.count("b"), j.list("b").len()), ("", 0, 0));
    for bad in [
        "", "{", "[1,", "[1 2]", r#"{"a"}"#, r#""\x""#, r#""\u12"#, "nul", "1 2", "\"a", "{1:2}",
    ] {
        assert_eq!(Json::parse(bad), None, "{bad}");
    }
    // half a surrogate pair is a mark, not a fault
    assert_eq!(Json::parse(r#""\ud83dx""#).unwrap().str(), "\u{FFFD}x");
    // nesting is bounded
    assert!(Json::parse(&"[".repeat(100_000)).is_none());
    // cut anywhere, it never panics
    let whole = r#"{"a":["\u00e9\\",{"b":-1.5}],"c":false}"#;
    for n in 0..whole.len() {
        assert_eq!(Json::parse(&whole[..n]), None, "{n}");
    }
}

#[test]
fn the_sign_in_is_pkces() {
    // RFC 7636, appendix B
    assert_eq!(
        challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    for (b, t) in [
        ("", ""),
        ("f", "Zg"),
        ("fo", "Zm8"),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg"),
    ] {
        assert_eq!(base64url(b.as_bytes()), t);
    }
    assert_eq!(percent("a b&c=\u{e9}"), "a%20b%26c%3D%C3%A9");
    let u = sign_in_url("id", "CH", "ST");
    assert!(
        u.starts_with("https://accounts.spotify.com/authorize?client_id=id&"),
        "{u}"
    );
    assert!(
        u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A43110%2Fcallback"),
        "{u}"
    );
    assert!(u.contains("state=ST") && u.contains("code_challenge=CH"));
    // it never asks to change the library or the playlists
    // the rights asked for, all of them: the library read, the player, and a
    // song kept (2026-12-16); no name, address, follow or picture right
    let asked: Vec<&str> = super::auth::SCOPES.split(' ').collect();
    assert_eq!(
        asked,
        [
            "playlist-read-private",
            "playlist-read-collaborative",
            "user-library-read",
            "user-read-recently-played",
            "user-read-playback-state",
            "user-modify-playback-state",
            "user-library-modify",
            "playlist-modify-private",
            "playlist-modify-public",
        ]
    );
}

#[test]
fn only_this_sign_ins_answer_is_taken() {
    let back = |q: &str| came_back(&format!("GET /callback?{q} HTTP/1.1\r\n\r\n"), "ST");
    assert_eq!(back("code=abc-1_2&state=ST"), Some(Ok("abc-1_2".into())));
    assert!(back("code=abc&state=other").unwrap().is_err());
    assert!(back("code=abc").unwrap().is_err());
    assert!(back("error=access_denied&state=ST").unwrap().is_err());
    assert!(back("code=a%22b\"&state=ST").unwrap().is_err());
    assert_eq!(came_back("GET /favicon.ico HTTP/1.1\r\n", "ST"), None);
    assert_eq!(
        came_back("POST /callback?code=a&state=ST HTTP/1.1", "ST"),
        None
    );
    assert!(
        came_back("GET /callback?code=a&state= HTTP/1.1", "")
            .unwrap()
            .is_err()
    );
}

#[test]
fn a_tokens_answer_is_read_or_said() {
    let ok =
        r#"{"access_token":"AAA","token_type":"Bearer","expires_in":3600,"refresh_token":"R"}"#;
    assert_eq!(
        token_of(200, ok).unwrap(),
        ("AAA".into(), 3600, Some("R".into()))
    );
    let same = r#"{"access_token":"AAA","expires_in":3600}"#;
    assert_eq!(token_of(200, same).unwrap().2, None);
    let ended = token_of(400, r#"{"error":"invalid_grant"}"#).unwrap_err();
    assert!(ended.contains("ended"), "{ended}");
    // a token that would end a header early is refused
    assert!(token_of(200, r#"{"access_token":"A\r\nX: y","expires_in":1}"#).is_err());
    assert!(token_of(200, "{}").is_err());
    assert!(token_of(503, "<html>").is_err());
}

#[test]
fn only_lists_we_know_are_asked_for() {
    let a = |q| List::asked(q);
    assert_eq!(a("k=1&l=songs"), Some((List::Songs, 0)));
    assert_eq!(a("l=albums&from=50"), Some((List::Albums, 50)));
    assert_eq!(
        a("l=album&id=4aawyAB9"),
        Some((List::Album("4aawyAB9".into()), 0))
    );
    assert_eq!(
        a("l=search&t=playlist&q=a%26b+c&from=10"),
        Some((List::Search(Find::Playlists, "a&b c".into()), 10))
    );
    assert_eq!(
        a("l=artist&q=AC%2FDC"),
        Some((List::Artist("AC/DC".into()), 0))
    );
    for bad in [
        "",
        "l=me",
        "l=album",
        "l=album&id=../me",
        "l=playlist&id=a%2Fb",
        "l=search&q=x",
        "l=search&t=show&q=x",
        "l=search&t=track&q=",
        "l=search&t=track&q=%",
        "l=search&t=track&q=%FF",
        "l=artist&q=",
        "l=songs&from=-1",
        "l=songs&from=999999999",
    ] {
        assert_eq!(a(bad), None, "{bad}");
    }
    let s = List::Search(Find::Artists, "a&limit=50".into()).path(20);
    assert_eq!(
        s,
        "/v1/search?type=artist&limit=10&offset=20&q=a%26limit%3D50"
    );
    // a quote in a name never ends the field it stands in
    let s = List::Artist("The \"X\"".into()).path(0);
    assert!(s.ends_with("q=artist%3A%22The%20%20X%20%22"), "{s}");
    assert_eq!(
        List::Playlist("x".into()).path(50),
        "/v1/playlists/x/items?limit=50&offset=50"
    );
}

#[test]
fn a_song_is_kept_where_it_was_asked_to_be_and_nowhere_else() {
    let u = "spotify:track:4iV5W9";
    let (how, path, body, list) = added(u, "spotify:playlist:aB1").unwrap();
    assert_eq!((how, path.as_str()), ("POST", "/v1/playlists/aB1/items"));
    assert_eq!(body, r#"{"uris":["spotify:track:4iV5W9"]}"#);
    assert_eq!(list, List::Playlist("aB1".into()));
    let (how, path, body, list) = added(u, "liked").unwrap();
    assert_eq!(
        (how, path.as_str()),
        ("PUT", "/v1/me/library?uris=spotify%3Atrack%3A4iV5W9")
    );
    assert!(body.is_empty() && list == List::Songs);
    for (u, to) in [
        ("spotify:album:a", "liked"),
        ("spotify:track:a\",\"b", "liked"),
        ("spotify:track:", "liked"),
        (u, "spotify:album:a"),
        (u, "spotify:playlist:../me"),
        (u, ""),
    ] {
        assert!(added(u, to).is_none(), "{u} {to}");
    }
    for (n, from) in [(0, 0), (1, 0), (50, 0), (51, 50), (100, 50), (101, 100)] {
        assert_eq!(last_page(n), from, "{n}");
    }
}

#[test]
fn what_plays_next_and_the_owners_own_playlists_are_lists() {
    let j = r#"{"currently_playing":{"uri":"spotify:track:0","name":"Now"},"queue":[{"uri":"spotify:track:1","name":"One","duration_ms":5},{"uri":"spotify:track:2","name":"Two"}]}"#;
    let j = Json::parse(j).unwrap();
    let (r, n) = List::Queue.rows(&j);
    let names: Vec<&str> = r.iter().map(|r| r.name.as_str()).collect();
    assert_eq!((names, n), (vec!["One", "Two"], 2));
    assert_eq!(List::Queue.next(&j, 0), None);
    assert_eq!(List::asked("l=queue&from=0"), Some((List::Queue, 0)));
    let j = r#"{"total":60,"items":[{"uri":"spotify:playlist:a","name":"Mine","items":{"total":3}},{"uri":"spotify:playlist:b","name":"Theirs"}]}"#;
    let j = Json::parse(j).unwrap();
    let (r, _) = List::Mine.rows(&j);
    assert_eq!((r.len(), r[0].name.as_str()), (1, "Mine"));
    // (on by what Spotify sent, the one left out too)
    assert_eq!(List::Mine.next(&j, 0), Some(2));
}

#[test]
fn an_answer_becomes_the_screens_lines() {
    let img = r#"[{"url":"https://i/640","width":640},{"url":"https://i/300","width":300},{"url":"http://i/plain","width":299}]"#;
    let track = format!(
        r#"{{"uri":"spotify:track:1","name":"One\tTwo","duration_ms":61000,"artists":[{{"name":"A"}},{{"name":"B"}}],"album":{{"name":"Al","images":{img}}}}}"#
    );
    let songs = format!(
        r#"{{"total":120,"items":[{{"track":{track}}},{{"track":null}},{{"track":{{"uri":"spotify:local:x","name":"file"}}}}]}}"#
    );
    let (r, total) = List::Songs.rows(&Json::parse(&songs).unwrap());
    assert_eq!(
        lines(&r, total, 50, Some(100)),
        "T\t120\t50\t100\nS\tspotify:track:1\tOne Two\tA, B\tAl\t61000\thttps://i/300\n"
    );
    // a playlist's entries by their new name, or the old one
    for k in ["item", "track"] {
        let j = Json::parse(&format!(r#"{{"total":1,"items":[{{"{k}":{track}}}]}}"#)).unwrap();
        assert_eq!(List::Playlist("x".into()).rows(&j).0.len(), 1, "{k}");
    }
    // heard twice, listed once
    let j = Json::parse(&format!(
        r#"{{"items":[{{"track":{track}}},{{"track":{track}}}]}}"#
    ));
    assert_eq!(List::Recent.rows(&j.unwrap()).1, 1);
    // his own playlist opens; another's only plays
    let j = Json::parse(
        r#"{"total":2,"items":[{"uri":"spotify:playlist:a","name":"Mine","items":{"total":9},"owner":{"display_name":"Me"}},{"uri":"spotify:playlist:b","name":"Theirs"},null]}"#,
    );
    let (r, _) = List::Playlists.rows(&j.unwrap());
    assert_eq!((r[0].kind, r[0].size, r[0].by.as_str()), ('P', 9, "Me"));
    assert_eq!((r.len(), r[1].kind), (2, 'p'));
    // a search's kinds: the next page begins after what was sent, what
    // plays nothing (null) counted too
    let j = Json::parse(
        r#"{"playlists":{"total":40,"items":[null,{"uri":"spotify:playlist:z","name":"Z"},null]},"artists":{"total":1,"items":[{"uri":"spotify:artist:q","name":"Q"}]}}"#,
    )
    .unwrap();
    let s = |f| List::Search(f, "z".into());
    let (r, total) = s(Find::Playlists).rows(&j);
    assert_eq!((r.len(), r[0].kind, total), (1, 'p', 40));
    assert_eq!(s(Find::Playlists).next(&j, 10), Some(13));
    assert_eq!(s(Find::Playlists).next(&j, 37), None);
    assert_eq!(s(Find::Artists).rows(&j).0[0].kind, 'R');
    assert_eq!(s(Find::Artists).next(&j, 0), None);
    assert_eq!(s(Find::Songs).rows(&j), (Vec::new(), 0));
    // the owner's own, by every word in any case
    let own = |n: &str| Row {
        name: n.into(),
        ..r[0].clone()
    };
    let own = [own("Road Trip 2025"), own("Gym"), own("trip to the coast")];
    let found: Vec<_> = mine(&own, "TRIP ro").into_iter().map(|r| r.name).collect();
    assert_eq!(found, ["Road Trip 2025"]);
    assert_eq!(mine(&own, "trip").len(), 2);
    // a name too long is cut at a letter
    let long = "\u{e9}".repeat(200);
    let j = Json::parse(&format!(
        r#"{{"items":[{{"uri":"spotify:track:1","name":"{long}"}}]}}"#
    ));
    let (r, _) = List::Album("x".into()).rows(&j.unwrap());
    assert!(lines(&r, 1, 0, None).len() < 200);
}

#[cfg(windows)]
#[test]
fn the_sign_in_is_sealed_to_the_account() {
    let sealed = super::seal::dpapi(b"a test's word", true).unwrap();
    assert!(!sealed.windows(6).any(|w| w == b"a test"));
    assert_eq!(
        super::seal::dpapi(&sealed, false).unwrap(),
        b"a test's word"
    );
    let mut bad = sealed;
    let n = bad.len();
    bad[n - 1] ^= 1;
    assert!(super::seal::dpapi(&bad, false).is_err());
}

mod player {
    use super::super::json::Json;
    use super::super::player::{Playing, Socket, commands};
    use rp_hublink::{Do, State};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    const SONG: &str = r#"{"uri":"spotify:track:1","entity_type":"track","decorations":{"identity":{"name":"My\tSong"},"visual_identity":{"cover":[{"url":"https://i/s","size":"small"},{"url":"https://i/l","size":"large"}]},"parent":{"entity":{"decorations":{"identity":{"name":"Album"}}}},"creators":[{"entity":{"decorations":{"identity":{"name":"A"}}}},{"entity":{"decorations":{"identity":{"name":"B"}}}}],"playback":{"duration_ms":210000}}}"#;

    /// Kit os-0041: no cover and no length on the X51v for Spotify's songs.
    /// Soloist's details are "when known" (its docs' own playback_state
    /// has neither cover nor album): a later event saying less keeps what
    /// was known, and what is still missing is asked of the Web API once.
    #[test]
    fn what_soloist_leaves_out_is_kept_or_looked_up_once() {
        let mut p = Playing::default();
        let full = format!(r#"{{"type":"track_changed","item":{SONG}}}"#);
        p.take(&Json::parse(&full).unwrap());
        // the same song again, bare (as the docs' example)
        let bare = r#"{"type":"playback_state","status":"playing","item":{"uri":"spotify:track:1","entity_type":"track","decorations":{"identity":{"name":"My Song"}}}}"#;
        p.take(&Json::parse(bare).unwrap());
        let line = p.line(0.0);
        assert!(
            line.contains("https://i/l") && line.contains("Album"),
            "{line}"
        );
        assert_eq!(p.to_look_up(), None, "nothing missing");
        // another song, bare: its length, album and cover asked once
        let other = bare.replace("track:1", "track:2Ab");
        p.take(&Json::parse(&other).unwrap());
        assert_eq!(p.to_look_up().as_deref(), Some("/v1/tracks/2Ab"));
        assert_eq!(p.to_look_up(), None, "asked once");
        let track = Json::parse(r#"{"duration_ms":185000,"album":{"name":"Their Album","images":[{"url":"https://i/640","width":640},{"url":"https://i/300","width":300},{"url":"http://i/64","width":64}]},"artists":[{"name":"C"}]}"#).unwrap();
        assert!(
            !p.looked_up("spotify:track:9", &track),
            "another song's answer"
        );
        assert!(p.looked_up("spotify:track:2Ab", &track));
        let line = p.line(0.0);
        for w in ["185000", "Their Album", "https://i/300"] {
            assert!(line.contains(w), "{w}: {line}");
        }
    }

    #[test]
    fn what_plays_is_kept_from_its_events() {
        let mut p = Playing::default();
        let mut take = |s: &str| {
            let changed = p.take(&Json::parse(s).unwrap());
            (changed, p.clone())
        };
        assert!(take(r#"{"type":"auth_state","logged_in":true}"#).0);
        let (_, n) = take(&format!(
            r#"{{"type":"playback_state","status":"playing","item":{SONG},"position":{{"position_ms":45000,"timestamp_ms":1000000,"speed":1.0}},"options":{{"shuffle":true,"repeat":"track"}}}}"#
        ));
        let want = State {
            there: true,
            playing: true,
            at: 47_000,
            long: 210_000,
            shuffle: true,
            repeat: 2,
            uri: "spotify:track:1",
            name: "My Song",
            by: "A, B",
            album: "Album",
            cover: "https://i/l",
        };
        assert_eq!(State::read(&n.line(1_002_000.0)), Some(want));
        // never past its end, nor before its anchor
        assert_eq!(State::read(&n.line(9e12)).unwrap().at, 210_000);
        assert_eq!(State::read(&n.line(0.0)).unwrap().at, 45_000);
        // the same event again changes nothing; an unknown one neither
        assert!(!take(r#"{"type":"playback_changed","status":"playing"}"#).0);
        assert!(!take(r#"{"type":"volume_changed","volume":3}"#).0);
        let (c, n) = take(r#"{"type":"playback_changed","status":"paused"}"#);
        assert!(c);
        assert_eq!(State::read(&n.line(9e12)).unwrap().at, 45_000);
        let (_, n) = take(r#"{"type":"auth_state","logged_in":false}"#);
        assert_eq!(n, Playing::default());
    }

    /// R872: Soloist's volume kept full, the X51v's own sets the loudness.
    #[test]
    fn soloist_turned_down_is_set_full_again() {
        use super::super::json::Json;
        use super::super::player::{FULL_VOLUME, turned_down};
        let j = |s: &str| Json::parse(s).unwrap();
        assert!(turned_down(&j(r#"{"type":"volume_changed","volume":40}"#)));
        assert!(!turned_down(&j(
            r#"{"type":"volume_changed","volume":100}"#
        )));
        assert!(!turned_down(&j(
            r#"{"type":"playback_changed","status":"paused"}"#
        )));
        assert!(FULL_VOLUME.contains(r#""command":"set_volume","volume":100"#));
    }

    #[test]
    fn asks_become_soloists_commands_and_nothing_else() {
        let play = commands(&Do::Play {
            uri: "spotify:album:x1",
            of: "",
        });
        assert_eq!(
            play[1],
            r#"{"type":"command","command":"play","uri":"spotify:album:x1"}"#
        );
        for d in [
            Do::Resume,
            Do::Pause,
            Do::Next,
            Do::Prev,
            Do::Seek(5),
            Do::Shuffle(true),
            Do::Repeat(0),
            Do::Repeat(1),
            Do::Repeat(2),
            Do::Queue("spotify:track:a"),
        ] {
            let c = commands(&d);
            assert!(!c.is_empty(), "{d:?}");
            for c in c {
                let j = Json::parse(&c).unwrap();
                assert_eq!(j.text("type"), "command");
            }
        }
        // a URI that would write its own JSON, a queue of an album
        for d in [
            Do::Play {
                uri: "spotify:track:a\",\"x\":\"",
                of: "",
            },
            Do::Play {
                uri: "file:a",
                of: "",
            },
            Do::Queue("spotify:album:a"),
            Do::Sound(true),
            Do::Page("l=songs"),
        ] {
            assert!(commands(&d).is_empty(), "{d:?}");
        }
    }

    #[test]
    fn its_websocket_is_spoken() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let (mut got, mut b) = (Vec::new(), [0u8; 1024]);
            while !got.ends_with(b"\r\n\r\n") {
                let n = c.read(&mut b).unwrap();
                got.extend_from_slice(&b[..n]);
            }
            let head = String::from_utf8(got).unwrap();
            let key = head.split("Sec-WebSocket-Key: ").nth(1).unwrap();
            assert_eq!(key.split("\r\n").next().unwrap().len(), 24);
            // the answer, a whole message, one in two pieces with a ping
            // between, and one longer than 125 bytes
            c.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n\x81\x02hi\x01\x02ab\x89\x01p")
                .unwrap();
            c.write_all(b"\x80\x01c\x81\x7e\x00\xc8").unwrap();
            c.write_all(&[b'x'; 200]).unwrap();
            let mut f = [0u8; 7 + 6 + 3];
            c.read_exact(&mut f[..7]).unwrap();
            assert_eq!((f[0], f[1]), (0x8A, 0x81));
            assert_eq!(f[6] ^ f[2], b'p');
            c.read_exact(&mut f[..9]).unwrap();
            assert_eq!((f[0], f[1]), (0x81, 0x83));
            let m = [f[6] ^ f[2], f[7] ^ f[3], f[8] ^ f[4]];
            assert_eq!(&m, b"yes");
            c.write_all(b"\x88\x00").unwrap();
        });
        let mut s = Socket::open(port).unwrap();
        let w = Duration::from_secs(5);
        assert_eq!(s.next(w).unwrap().as_deref(), Some("hi"));
        assert_eq!(s.next(w).unwrap().as_deref(), Some("abc"));
        assert_eq!(s.next(w).unwrap().unwrap().len(), 200);
        s.send("yes").unwrap();
        assert!(s.next(w).is_err());
        server.join().unwrap();
        assert!(Socket::open(port).is_err());
    }
}

mod service {
    use super::super::json::Json;
    use super::super::library::List;
    use super::super::service::{cover_at, play_body, playing_other};

    /// R929 (the owner 2026-12-21: "only able to select the top song"): the
    /// song asked for is checked against what Spotify plays, relinked or not.
    #[test]
    fn another_song_playing_is_seen_and_the_asked_one_is_not_mistaken() {
        let j = |t: &str| Json::parse(t).unwrap();
        let top = j(r#"{"item":{"uri":"spotify:track:top"}}"#);
        assert!(playing_other(&top, "spotify:track:third"));
        assert!(!playing_other(&top, "spotify:track:top"));
        let relinked =
            j(r#"{"item":{"uri":"spotify:track:b","linked_from":{"uri":"spotify:track:a"}}}"#);
        assert!(!playing_other(&relinked, "spotify:track:a"));
        assert!(
            !playing_other(&j("{}"), "spotify:track:a"),
            "nothing playing yet"
        );
    }

    #[test]
    fn covers_come_from_spotify_alone() {
        assert_eq!(
            cover_at("https://i.scdn.co/image/ab67"),
            Some(("i.scdn.co", "/image/ab67"))
        );
        for bad in [
            "http://i.scdn.co/image/a",
            "https://i.scdn.co.evil.org/a",
            "https://i.scdn.co@evil.org/a",
            "https://i.scdn.co:8080/a",
            "https://127.0.0.1/a",
            "https://i.scdn.co/../a",
            "https://i.scdn.co/a?b\r\nX: y",
            "https://i.scdn.co",
        ] {
            assert_eq!(cover_at(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_song_plays_on_through_its_list() {
        let j = Json::parse(
            r#"{"items":[{"track":{"uri":"spotify:track:1"}},{"track":{"uri":"spotify:track:2"}},{"track":{"uri":"spotify:track:3"}}]}"#,
        )
        .unwrap();
        let pages = [List::Songs.rows(&j).0];
        let b = play_body("spotify:track:2", "", &pages);
        assert_eq!(b, r#"{"uris":["spotify:track:2","spotify:track:3"]}"#);
        // one no page holds plays alone
        let b = play_body("spotify:track:9", "", &pages);
        assert_eq!(b, r#"{"uris":["spotify:track:9"]}"#);
        let b = play_body("spotify:track:2", "spotify:playlist:p", &pages);
        let j = Json::parse(&b).unwrap();
        assert_eq!(j.text("context_uri"), "spotify:playlist:p");
        assert_eq!(j.get("offset").unwrap().text("uri"), "spotify:track:2");
    }
}

/// Kit os-0041: play did nothing while Soloist waited for its sign-in; the
/// X51v is told the one step that signs it in.
#[test]
fn an_unsigned_soloist_is_named_as_the_step_to_take() {
    use super::player::Playing;
    use super::service::not_a_device;
    let mut p = Playing::default();
    assert!(!p.signed_in());
    assert!(not_a_device(p.signed_in()).starts_with("Sign Soloist in"));
    p.take(&Json::parse(r#"{"type":"auth_state","logged_in":true}"#).unwrap());
    assert!(p.signed_in());
    assert!(not_a_device(true).contains("isn't among"));
}

/// R871: a cover past the X51v's 32 KB answer (as one Spotify file in
/// three) is made Music's 176 px and under the limit, a baseline JPEG the
/// X51v's decoder reads whole, its picture the source's; a progressive
/// one too.
#[test]
fn every_cover_is_made_music_s_size_and_fits_the_answer() {
    for (name, jpeg) in [
        (
            "93 KB",
            &include_bytes!("../../../../shell/pim/src/jpeg_fixtures/wall.jpg")[..],
        ),
        (
            "43 KB 4:4:4",
            &include_bytes!("../../../../shell/pim/src/jpeg_fixtures/base444.jpg")[..],
        ),
        (
            "progressive",
            &include_bytes!("../../../../shell/pim/src/jpeg_fixtures/prog.jpg")[..],
        ),
    ] {
        let out = crate::spotify::service::fitted_cover(jpeg).unwrap();
        assert!(
            out.len() <= crate::spotify::service::COVER_SENT,
            "{name}: {}",
            out.len()
        );
        // read back as the X51v reads it: the size, and the picture's
        let side = rp_app::kit::MUSIC_SLEEVE;
        let decode = |j: &[u8]| {
            let mut d = rp_pim::jpeg::Decoder::sized(side, side);
            let mut acc = vec![0u32; d.words()];
            let mut at = 0;
            while let rp_pim::jpeg::Progress::More(n) = d.feed(&j[at..], true, &mut acc).unwrap() {
                at += n;
            }
            let n = usize::from(side);
            let px: Vec<(u8, u8, u8)> = (0..n * n).map(|i| d.rgb(&acc, i % n, i / n)).collect();
            (d.size(), px)
        };
        let (size, ours) = decode(&out);
        assert_eq!(size, (u32::from(side), u32::from(side)), "{name}");
        let (_, theirs) = decode(jpeg);
        let err: f64 = ours
            .iter()
            .zip(&theirs)
            .map(|(a, b)| {
                f64::from(a.0.abs_diff(b.0))
                    + f64::from(a.1.abs_diff(b.1))
                    + f64::from(a.2.abs_diff(b.2))
            })
            .sum::<f64>()
            / (ours.len() * 3) as f64;
        // (the panel's step is 8 levels red and blue, 4 green)
        assert!(err < 3.0, "{name}: {err:.2} levels off on average");
    }
}

#[test]
#[ignore = "R871 measurement"]
fn cover_quality_sweep() {
    let side = rp_app::kit::MUSIC_SLEEVE;
    let n = usize::from(side);
    let decode = |j: &[u8]| {
        let mut d = rp_pim::jpeg::Decoder::sized(side, side);
        let mut acc = vec![0u32; d.words()];
        let mut at = 0;
        while let rp_pim::jpeg::Progress::More(k) = d.feed(&j[at..], true, &mut acc).unwrap() {
            at += k;
        }
        (0..n * n)
            .flat_map(|i| {
                let p = d.rgb(&acc, i % n, i / n);
                [p.0, p.1, p.2]
            })
            .collect::<Vec<u8>>()
    };
    for f in [
        "wall.jpg",
        "base444.jpg",
        "prog.jpg",
        "base420.jpg",
        "camera.jpg",
    ] {
        let src = std::fs::read(format!("../../shell/pim/src/jpeg_fixtures/{f}")).unwrap();
        let rgb = decode(&src);
        for q in [60u8, 75, 85, 92, 100] {
            for (how, out) in [
                ("4:2:0", crate::capture::jpeg::encode(&rgb, n, n, q)),
                ("4:4:4", crate::capture::jpeg::encode_full(&rgb, n, n, q)),
            ] {
                let back = decode(&out);
                let err: f64 = rgb
                    .iter()
                    .zip(&back)
                    .map(|(a, b)| f64::from(a.abs_diff(*b)))
                    .sum::<f64>()
                    / rgb.len() as f64;
                std::println!(
                    "{f} {} B src, {how} q{q}: {} B, {err:.2} levels",
                    src.len(),
                    out.len()
                );
            }
        }
    }
}
