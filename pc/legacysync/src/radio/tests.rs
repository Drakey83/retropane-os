use super::*;

fn json(s: &str) -> Json {
    Json::parse(s).unwrap()
}

fn one(name: &str, codec: &str, hls: u32, url: &str) -> String {
    format!(
        r#"{{"stationuuid":"id-{name}","name":"{name}","url":"{url}","url_resolved":"{url}","favicon":"https://x.example/{name}.png","tags":"vaporwave,chill","country":"Japan","codec":"{codec}","bitrate":128,"hls":{hls},"votes":1204}}"#
    )
}

#[test]
fn only_the_stations_the_x51v_plays_are_kept() {
    let all = json(&format!(
        "[{},{},{},{}]",
        one("Starlight", "MP3", 0, "http://s.example:8000/live"),
        one("Lists", "MP3", 1, "http://h.example/a.m3u8"),
        one("Odd", "WMA", 0, "http://w.example/x"),
        one("Plain", "AAC", 0, "rtmp://r.example/x"),
    ));
    let Json::List(all) = all else { panic!() };
    let kept: Vec<_> = all.iter().filter_map(|s| station(s, None)).collect();
    assert_eq!(kept.len(), 1);
    let s = &kept[0];
    assert_eq!((s.name.as_str(), s.how.as_str()), ("Starlight", "128K MP3"));
    assert_eq!((s.group.as_str(), s.more.as_str()), ("Vaporwave", "Japan"));
    assert_eq!(s.hue, 15, "vaporwave's place on the dial");
}

#[test]
fn a_page_is_the_libraries_lines_with_where_the_needle_goes() {
    let rows: Vec<Station> = (0..120)
        .map(|k| Station {
            id: format!("id{k}"),
            name: format!("Station\t{k}"),
            url: format!("http://s.example/{k}"),
            logo: String::new(),
            group: if k < 60 { "Pop".into() } else { "Jazz".into() },
            more: "Japan".into(),
            how: "128K MP3".into(),
            votes: k,
            hue: 0,
        })
        .collect();
    let d = Directory::default();
    lock(&d.lists).insert(
        "genres".into(),
        List {
            at: Some(Instant::now()),
            rows: Arc::new(rows),
        },
    );
    let p = d.page("r=genres&from=50").unwrap();
    let mut l = p.lines();
    assert_eq!(l.next(), Some("T\t120\t50\t100\t50"));
    // (a tab in a name is no field's end)
    assert_eq!(
        l.next(),
        Some("Z\thttp://s.example/50\tStation 50\tPop, Japan\t128K MP3\t50\tradio:id50")
    );
    assert_eq!(p.lines().count(), 51);
    // a genre's first station: the page from half a page before it
    let p = d.page("r=genres&at=jazz").unwrap();
    assert!(p.starts_with("T\t120\t35\t85\t60\n"), "{p}");
    assert!(d.page("r=genres&at=polka").is_err());
    assert!(d.page("r=nothing").is_err());
}

#[test]
fn a_search_s_words_come_back_whole() {
    assert_eq!(unescaped("lo-fi+hip%20hop%E3%81%82"), "lo-fi hip hopあ");
    assert_eq!(unescaped("100%"), "100%");
    assert_eq!(escaped("hip hop"), "hip%20hop");
}

#[test]
fn a_logo_is_never_fetched_from_a_private_network() {
    assert_eq!(
        parts("http://a.example:8080/x.png"),
        Some(("a.example", 8080, false, "/x.png"))
    );
    assert_eq!(
        parts("https://a.example"),
        Some(("a.example", 443, true, "/"))
    );
    assert_eq!(parts("ftp://a.example/"), None);
    for h in [
        "localhost",
        "192.168.1.1",
        "10.0.0.2",
        "127.0.0.1",
        "router",
        "[::1]",
        "nas.local",
    ] {
        assert!(private(h), "{h}");
    }
    for h in ["a.example", "8.8.8.8"] {
        assert!(!private(h), "{h}");
    }
    assert!(logo("http://192.168.1.1/admin.png").is_err());
}

#[test]
fn a_dark_logo_on_a_clear_ground_gets_a_light_tile() {
    // a black square on a clear ground
    let mut rgba = vec![[0u8, 0, 0, 0]; 64 * 64];
    for y in 20..44 {
        for x in 20..44 {
            rgba[y * 64 + x] = [0, 0, 0, 255];
        }
    }
    let n = 176;
    let px = sleeve::paint(n, 0, Some(&Logo { w: 64, h: 64, rgba }));
    assert_eq!(px.len(), n * n * 3);
    let at = |x: usize, y: usize| px[(y * n + x) * 3];
    // the tile's corner: light; its middle: the logo's black; past it: glass
    let (tx, ty) = (
        (0.18 * n as f32) as usize + 14,
        (0.12 * n as f32) as usize + 14,
    );
    assert!(at(tx, ty) > 200, "{}", at(tx, ty));
    assert!(at(n / 2, (0.44 * n as f32) as usize) < 40);
    assert!(at(4, n - 4) < 40);
    // no logo: the broadcast in the genre's colors, never a bare tile
    let made = sleeve::paint(n, 3, None);
    assert_ne!(made, px);
}

/// The real directory read and five real sleeves made, into
/// `RP_RADIO_OUT` (run by hand: `cargo test -p rp-legacysync --lib
/// radio::tests::the_real_directory -- --ignored`).
#[test]
#[ignore = "reads the internet"]
fn the_real_directory() {
    let d = Directory::default();
    let out =
        std::path::PathBuf::from(std::env::var("RP_RADIO_OUT").unwrap_or_else(|_| ".".into()));
    for list in ["popular", "genres", "places"] {
        let t = Instant::now();
        let p = d.page(&format!("r={list}&from=0")).unwrap();
        println!(
            "{list}: {} in {:?}; {}",
            p.lines().next().unwrap(),
            t.elapsed(),
            p.len()
        );
    }
    let p = d.page("r=genres&at=vaporwave").unwrap();
    println!("{}", p.lines().take(4).collect::<Vec<_>>().join("\n"));
    println!(
        "{}",
        d.page("r=find&q=jazz")
            .unwrap()
            .lines()
            .take(3)
            .collect::<Vec<_>>()
            .join("\n")
    );
    for (k, line) in p.lines().skip(26).take(5).enumerate() {
        let id = line.rsplit("radio:").next().unwrap();
        let s = lock(&d.known).get(id).cloned().unwrap();
        println!(
            "  logo {:?}: {:?}",
            s.logo,
            logo(&s.logo).map(|l| (l.w, l.h)).err()
        );
        let b = d.sleeve(id).unwrap();
        std::fs::write(out.join(format!("sleeve{k}.jpg")), &b).unwrap();
        println!("{line} -> {} bytes", b.len());
    }
}
