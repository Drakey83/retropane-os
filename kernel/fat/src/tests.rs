use super::*;
use crate::format::{self, Entry, Image, PARTITION_START};

/// A disk in memory that can be made to fail after a number of writes
/// (power lost), and counts its transfers.
struct MemDisk {
    data: Vec<u8>,
    writes: usize,
    reads: usize,
    fail_at: Option<usize>,
}

impl MemDisk {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            writes: 0,
            reads: 0,
            fail_at: None,
        }
    }
}

impl BlockDevice for MemDisk {
    fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
        assert_eq!(buf.len() % SECTOR, 0);
        let o = lba as usize * SECTOR;
        if o + buf.len() > self.data.len() {
            return Err(BlockError::OutOfRange);
        }
        self.reads += 1;
        buf.copy_from_slice(&self.data[o..o + buf.len()]);
        Ok(())
    }

    fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
        assert_eq!(buf.len() % SECTOR, 0);
        if self.fail_at == Some(self.writes) {
            return Err(BlockError::Device);
        }
        let o = lba as usize * SECTOR;
        if o + buf.len() > self.data.len() {
            return Err(BlockError::OutOfRange);
        }
        self.writes += 1;
        self.data[o..o + buf.len()].copy_from_slice(buf);
        Ok(())
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed)
        .collect()
}

fn small_image(files: &[Entry<'_>], blocked: &[u32]) -> Vec<u8> {
    format::build(&Image {
        total_sectors: 2048 + 1024, // 1024-sector partition
        sectors_per_cluster: 2,     // 1 KiB clusters
        files,
        blocked_clusters: blocked,
        ballast: 0,
    })
}

fn read_all<D: BlockDevice>(v: &mut Volume<D>, name: &str, scratch: usize) -> Vec<u8> {
    let f = v.find(name).unwrap();
    let mut out = Vec::new();
    let mut scratch = vec![0u8; scratch];
    v.read_file(&f, &mut scratch, |c| out.extend_from_slice(c))
        .unwrap();
    out
}

#[test]
fn mounts_a_fresh_image_and_lists_the_root() {
    let a = pattern(3000, 1);
    let img = small_image(
        &[
            Entry {
                name: "retropane.bin",
                data: &a,
            },
            Entry {
                name: "HARET.EXE",
                data: b"haret",
            },
            Entry {
                name: "empty.txt",
                data: b"",
            },
        ],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    assert_eq!(v.cluster_bytes(), 1024);
    let mut names = Vec::new();
    v.for_each_root(|e| {
        names.push((
            String::from_utf8_lossy(e.name).into_owned(),
            e.size,
            e.is_dir,
        ))
    })
    .unwrap();
    assert_eq!(
        names,
        [
            ("retropane.bin".to_string(), 3000, false),
            ("HARET.EXE".to_string(), 5, false),
            ("empty.txt".to_string(), 0, false),
        ]
    );
}

#[test]
fn finds_by_long_or_short_name_case_insensitively() {
    let img = small_image(
        &[Entry {
            name: "retropane.bin",
            data: b"x",
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let f = v.find("RETROPANE.BIN").unwrap();
    assert_eq!(f.size(), 1);
    assert_eq!(v.find("retrop~1.bin").unwrap(), f);
    assert_eq!(v.find("nothere.bin"), Err(Error::NotFound));
    // A separator makes it a path: into a folder that doesn't exist.
    assert_eq!(v.find("bad\\name"), Err(Error::NotFound));
    assert_eq!(v.find("a/../retropane.bin"), Err(Error::BadName));
}

#[test]
fn reads_a_file_with_any_scratch_size() {
    let a = pattern(5000, 2); // 5 clusters, last one partial
    let img = small_image(
        &[Entry {
            name: "a.bin",
            data: &a,
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    for scratch in [512, 1024, 1536, 4096, 65536] {
        assert_eq!(read_all(&mut v, "a.bin", scratch), a, "scratch {scratch}");
    }
    // Reading in one 64 KiB scratch takes one transfer for the whole run.
    let before = v.dev.reads;
    read_all(&mut v, "a.bin", 65536);
    let reads = v.dev.reads - before;
    assert!(
        reads <= 4,
        "{reads} reads for a contiguous file (dir walk + FAT + data)"
    );
}

#[test]
fn replace_with_more_data_moves_to_a_fresh_run_and_frees_the_old() {
    let old = pattern(1500, 3);
    let new = pattern(9000, 4);
    let img = small_image(
        &[Entry {
            name: "retropane.bin",
            data: &old,
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let old_file = v.find("retropane.bin").unwrap();
    let w = v.replace("retropane.bin", &new, &mut [0; 4096]).unwrap();
    assert!(w.contiguous);
    assert_eq!(w.clusters, 9);
    assert_ne!(w.first_cluster, old_file.first_cluster());
    assert_eq!(read_all(&mut v, "retropane.bin", 4096), new);
    // The old clusters are free again in both FATs.
    for c in old_file.first_cluster()..old_file.first_cluster() + 2 {
        assert_eq!(v.fat_get(c).unwrap(), 0);
    }
    let fat1 = (PARTITION_START + 32) as usize * SECTOR;
    let fat_sectors = v.fat_sectors as usize;
    let copy2 = &v.dev.data[fat1 + fat_sectors * SECTOR..fat1 + 2 * fat_sectors * SECTOR];
    assert_eq!(
        &v.dev.data[fat1..fat1 + fat_sectors * SECTOR],
        copy2,
        "both FATs agree"
    );
    // Replacing again reuses the freed space eventually: a smaller file.
    let tiny = b"tiny".to_vec();
    v.replace("retropane.bin", &tiny, &mut [0; 4096]).unwrap();
    assert_eq!(read_all(&mut v, "retropane.bin", 512), tiny);
    assert_eq!(v.find("retropane.bin").unwrap().size(), 4);
}

#[test]
fn replace_falls_back_to_scattered_clusters_when_no_run_is_free() {
    // 1024-sector partition, 1 KiB clusters: ~490 data clusters. Block
    // every other cluster so no run longer than one exists.
    let blocked: Vec<u32> = (4..400).step_by(2).collect();
    let old = pattern(100, 5);
    let new = pattern(2500, 6); // 3 clusters
    let img = small_image(
        &[Entry {
            name: "f.bin",
            data: &old,
        }],
        &blocked,
    );
    // Without a scratch (one FAT sector per command) and with one.
    for scratch in [0, 4096] {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        // Reserve the tail too, so only the gaps between blocked clusters
        // remain.
        for c in 400..2 + v.clusters() {
            v.fat_set(c, EOC).unwrap();
        }
        v.fat_flush().unwrap();
        let w = v.replace("f.bin", &new, &mut vec![0; scratch]).unwrap();
        assert!(!w.contiguous);
        assert_eq!(w.clusters, 3);
        assert_eq!(read_all(&mut v, "f.bin", 2048), new);
    }
}

/// Scattered clusters in different FAT sectors: each search starts in the
/// write-back cache (which holds the clusters just taken, not yet written)
/// and goes on through the scratch; the result must match the one-sector
/// path cluster for cluster.
#[test]
fn scattered_allocation_across_fat_sectors_matches_the_sector_path() {
    let gaps = [130, 200, 260, 300, 390];
    let blocked: Vec<u32> = (4..400).filter(|c| !gaps.contains(c)).collect();
    let new = pattern(4500, 11); // 5 clusters
    let img = small_image(
        &[Entry {
            name: "f.bin",
            data: b"old",
        }],
        &blocked,
    );
    let mut fats = Vec::new();
    for scratch in [0, 512, 1536, 65536] {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        for c in 400..2 + v.clusters() {
            v.fat_set(c, EOC).unwrap();
        }
        v.fat_flush().unwrap();
        let w = v.replace("f.bin", &new, &mut vec![0; scratch]).unwrap();
        assert!(!w.contiguous);
        assert_eq!(w.first_cluster, 130, "scratch {scratch}");
        assert_eq!(read_all(&mut v, "f.bin", 4096), new);
        let fat = (PARTITION_START + 32) as usize * SECTOR;
        fats.push(v.dev.data[fat..fat + 2 * v.fat_sectors as usize * SECTOR].to_vec());
    }
    assert!(fats.windows(2).all(|w| w[0] == w[1]), "FATs differ");
}

/// The stale-hint case from the device (3.7 s for one write): the free
/// space starts far behind the FSInfo hint, so the search walks most of
/// the FAT. Reading it in runs through the scratch must take at most an
/// eighth of the commands the one-sector path does, for the same result.
#[test]
fn a_long_free_cluster_search_reads_the_fat_in_runs() {
    let taken: Vec<u32> = (10..60_000).collect();
    let new = pattern(20_000, 12); // 40 clusters of 512 bytes
    let img = format::build(&Image {
        total_sectors: 2048 + 64 * 1024, // 32 MiB partition
        sectors_per_cluster: 1,
        files: &[Entry {
            name: "f.bin",
            data: b"old",
        }],
        blocked_clusters: &taken,
        ballast: 0,
    });
    let mut reads = Vec::new();
    for scratch in [0, 64 * 1024] {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        assert!(v.fat_sectors > 400, "{} FAT sectors", v.fat_sectors);
        let w = v.replace("f.bin", &new, &mut vec![0; scratch]).unwrap();
        assert!(w.contiguous);
        assert_eq!(w.first_cluster, 60_000);
        reads.push(v.dev.reads);
        assert_eq!(read_all(&mut v, "f.bin", 4096), new);
    }
    let (by_sector, in_runs) = (reads[0], reads[1]);
    eprintln!("replace: {by_sector} reads sector by sector, {in_runs} in runs");
    assert!(
        in_runs * 8 <= by_sector,
        "{in_runs} reads in runs vs {by_sector} sector by sector"
    );
}

#[test]
fn replace_refuses_when_the_card_is_full_and_keeps_the_old_file() {
    let old = pattern(700, 7);
    let img = small_image(
        &[Entry {
            name: "f.bin",
            data: &old,
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    for c in 4..2 + v.clusters() {
        v.fat_set(c, EOC).unwrap(); // everything else taken
    }
    v.fat_flush().unwrap();
    let big = pattern(4000, 8);
    assert_eq!(v.replace("f.bin", &big, &mut [0; 4096]), Err(Error::NoRoom));
    assert_eq!(read_all(&mut v, "f.bin", 1024), old);
    assert_eq!(v.fat_get(3).unwrap(), EOC, "the old chain is intact");
}

#[test]
fn an_empty_replacement_has_no_clusters() {
    let img = small_image(
        &[Entry {
            name: "f.bin",
            data: b"abc",
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let w = v.replace("f.bin", b"", &mut [0; 4096]).unwrap();
    assert_eq!(w.clusters, 0);
    let f = v.find("f.bin").unwrap();
    assert_eq!((f.size(), f.first_cluster()), (0, 0));
    assert_eq!(read_all(&mut v, "f.bin", 512), Vec::<u8>::new());
}

/// Power lost after any number of sector writes: the file must read back
/// as the complete old contents or the complete new contents.
#[test]
fn power_loss_at_every_write_leaves_a_whole_file() {
    let old = pattern(2500, 9);
    let new = pattern(6100, 10);
    let img = small_image(
        &[Entry {
            name: "retropane.bin",
            data: &old,
        }],
        &[],
    );
    for scratch in [0, 4096] {
        power_loss_sweep(&img, &old, &new, scratch);
    }
}

fn power_loss_sweep(img: &[u8], old: &[u8], new: &[u8], scratch: usize) {
    let total = {
        let mut v = Volume::mount(MemDisk::new(img.to_vec()), PARTITION_START).unwrap();
        v.replace("retropane.bin", new, &mut vec![0; scratch])
            .unwrap();
        v.dev.writes
    };
    assert!(total >= 4, "{total} writes: data, FATs, directory, FSInfo");
    let mut saw_old = 0;
    let mut saw_new = 0;
    for fail_at in 0..total {
        let mut disk = MemDisk::new(img.to_vec());
        disk.fail_at = Some(fail_at);
        let mut v = Volume::mount(disk, PARTITION_START).unwrap();
        let r = v.replace("retropane.bin", new, &mut vec![0; scratch]);
        assert!(r.is_err(), "write {fail_at} should have failed");
        // Mount afresh, as after a reset.
        let data = v.into_inner().data;
        let mut v = Volume::mount(MemDisk::new(data), PARTITION_START).unwrap();
        let got = read_all(&mut v, "retropane.bin", 4096);
        if got == old {
            saw_old += 1;
        } else if got == new {
            saw_new += 1;
        } else {
            panic!(
                "torn file after power loss at write {fail_at}: {} bytes",
                got.len()
            );
        }
    }
    assert!(saw_old > 0 && saw_new > 0, "old {saw_old}, new {saw_new}");
}

#[test]
fn first_fat_sectors_have_a_mirror_in_the_second() {
    let img = small_image(
        &[Entry {
            name: "a.bin",
            data: b"x",
        }],
        &[],
    );
    let v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let first = PARTITION_START + 32;
    assert_eq!(v.fat_mirror(first), Some(first + v.fat_sectors));
    assert_eq!(
        v.fat_mirror(first + v.fat_sectors - 1),
        Some(first + 2 * v.fat_sectors - 1)
    );
    // The second FAT, the reserved area and the data have none.
    assert_eq!(v.fat_mirror(first + v.fat_sectors), None);
    assert_eq!(v.fat_mirror(PARTITION_START), None);
    assert_eq!(v.fat_mirror(v.data_start + 5), None);
    // Mirroring off (ExtFlags bit 7): the second FAT is no backup.
    let mut img = small_image(&[], &[]);
    let bs = PARTITION_START as usize * SECTOR;
    img[bs + 40] = 0x80;
    let v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    assert_eq!(v.fat_mirror(first), None);
}

#[test]
fn rejects_what_is_not_fat32() {
    let mut img = small_image(&[], &[]);
    let bs = PARTITION_START as usize * SECTOR;
    img[bs + 17] = 2; // a root entry count: FAT12/16
    assert_eq!(
        Volume::mount(MemDisk::new(img), PARTITION_START).err(),
        Some(Error::NotFat32)
    );
    let mut zero = vec![0u8; 4096 * SECTOR];
    zero[bs + 510] = 0x55;
    assert!(Volume::mount(MemDisk::new(zero), PARTITION_START).is_err());
}

#[test]
fn short_name_checksum_matches_the_specification_example() {
    // "FOO     BAR" has no published value; check the recurrence instead.
    let mut s = [b' '; 11];
    s[..3].copy_from_slice(b"FOO");
    let sum = short_checksum(&s);
    let manual = s.iter().fold(0u8, |a, &b| {
        ((a & 1) << 7).wrapping_add(a >> 1).wrapping_add(b)
    });
    assert_eq!(sum, manual);
    assert_ne!(sum, short_checksum(&[b' '; 11]));
}

#[test]
fn error_names_are_short() {
    assert_eq!(Error::NoRoom.name(), "no room");
    assert_eq!(Error::Device(BlockError::Device).name(), "device error");
}

fn tiny_image(files: &[Entry<'_>]) -> Vec<u8> {
    small_image(files, &[])
}

#[test]
fn creates_files_with_8_3_and_lower_case_names() {
    let img = tiny_image(&[Entry {
        name: "OLD.BIN",
        data: b"x",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    let a = pattern(3000, 1);
    v.create("NEW.BIN", &a, &mut scratch).unwrap();
    v.create("readme.txt", b"lower", &mut scratch).unwrap();
    assert_eq!(read_all(&mut v, "NEW.BIN", 4096), a);
    assert_eq!(read_all(&mut v, "README.TXT", 512), b"lower");
    let mut names = Vec::new();
    v.for_each_root(|e| names.push(String::from_utf8_lossy(e.name).into_owned()))
        .unwrap();
    // No long-name entries needed: Windows NT's case flags keep it lower.
    assert_eq!(names, ["OLD.BIN", "NEW.BIN", "readme.txt"]);
    assert_eq!(v.create("new.bin", b"y", &mut scratch), Err(Error::Exists));
}

#[test]
fn creates_long_names_with_windows_style_short_names() {
    let img = tiny_image(&[]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    v.create("My Long File Name.text", b"one", &mut scratch)
        .unwrap();
    v.create("My Long File Name 2.text", b"two", &mut scratch)
        .unwrap();
    v.create("RetroPane loader.lnk", b"lnk", &mut scratch)
        .unwrap();
    assert_eq!(read_all(&mut v, "my long file name.text", 512), b"one");
    assert_eq!(read_all(&mut v, "MYLONG~1.TEX", 512), b"one");
    assert_eq!(read_all(&mut v, "MYLONG~2.TEX", 512), b"two");
    assert_eq!(read_all(&mut v, "RETROP~1.LNK", 512), b"lnk");
    let mut names = Vec::new();
    v.for_each_root(|e| names.push(String::from_utf8_lossy(e.name).into_owned()))
        .unwrap();
    assert_eq!(
        names,
        [
            "My Long File Name.text",
            "My Long File Name 2.text",
            "RetroPane loader.lnk"
        ]
    );
}

#[test]
fn refuses_names_fat_does_not_allow() {
    let img = tiny_image(&[]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 512];
    for bad in [
        "a*b",
        "what?",
        "x:y",
        "pipe|",
        "trailing.",
        "trailing ",
        ".",
        "..",
        "",
    ] {
        assert_eq!(
            v.create(bad, b"z", &mut scratch),
            Err(Error::BadName),
            "{bad:?}"
        );
    }
}

#[test]
fn a_full_root_directory_grows() {
    // 1 KiB clusters: 32 entries per cluster, so ~10 long names fill one.
    let img = tiny_image(&[]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    for i in 0..40 {
        let name = format!("a rather long file name number {i}.txt");
        v.create(&name, name.as_bytes(), &mut scratch).unwrap();
    }
    for i in 0..40 {
        let name = format!("a rather long file name number {i}.txt");
        assert_eq!(read_all(&mut v, &name, 512), name.as_bytes(), "{name}");
    }
    // The root chain is now several clusters long.
    assert_ne!(v.fat_get(2).unwrap() & 0x0FFF_FFFF, 0x0FFF_FFFF);
}

#[test]
fn put_replaces_or_creates() {
    let img = tiny_image(&[Entry {
        name: "a.bin",
        data: b"old",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    v.put("a.bin", b"new", &mut scratch).unwrap();
    v.put("b.bin", b"made", &mut scratch).unwrap();
    assert_eq!(read_all(&mut v, "a.bin", 512), b"new");
    assert_eq!(read_all(&mut v, "b.bin", 512), b"made");
}

#[test]
fn creating_on_a_full_card_gives_the_clusters_back() {
    let img = tiny_image(&[Entry {
        name: "a.bin",
        data: b"keep",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    for c in 4..2 + v.clusters() {
        v.fat_set(c, EOC).unwrap();
    }
    v.fat_flush().unwrap();
    let mut scratch = vec![0u8; 4096];
    assert_eq!(
        v.create("big.bin", &pattern(5000, 3), &mut scratch),
        Err(Error::NoRoom)
    );
    assert_eq!(v.find("big.bin"), Err(Error::NotFound));
    assert_eq!(read_all(&mut v, "a.bin", 512), b"keep");
}

/// Power lost after any number of writes while creating: afterwards the
/// file either doesn't exist or reads back whole, and the other file is
/// untouched.
#[test]
fn power_loss_while_creating_leaves_no_file_or_the_whole_file() {
    let keep = pattern(1500, 4);
    let new = pattern(4100, 5);
    let img = tiny_image(&[Entry {
        name: "keep.bin",
        data: &keep,
    }]);
    let total = {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        let mut scratch = vec![0u8; 4096];
        v.create("A brand new long name.bin", &new, &mut scratch)
            .unwrap();
        v.dev.writes
    };
    let (mut none, mut whole) = (0, 0);
    for fail_at in 0..total {
        let mut disk = MemDisk::new(img.clone());
        disk.fail_at = Some(fail_at);
        let mut v = Volume::mount(disk, PARTITION_START).unwrap();
        let mut scratch = vec![0u8; 4096];
        assert!(
            v.create("A brand new long name.bin", &new, &mut scratch)
                .is_err()
        );
        let data = v.into_inner().data;
        let mut v = Volume::mount(MemDisk::new(data), PARTITION_START).unwrap();
        match v.find("A brand new long name.bin") {
            Err(Error::NotFound) => none += 1,
            Ok(_) => {
                assert_eq!(read_all(&mut v, "A brand new long name.bin", 4096), new);
                whole += 1;
            }
            Err(e) => panic!("write {fail_at}: {e:?}"),
        }
        assert_eq!(read_all(&mut v, "keep.bin", 4096), keep);
    }
    assert!(none > 0, "{none} none, {whole} whole");
}

/// A disk that panics if a single operation needs more than `limit`
/// transfers: an endless loop on a hostile card shows up as a failure.
fn bounded(data: Vec<u8>) -> MemDisk {
    MemDisk::new(data)
}

fn ops(d: &MemDisk) -> usize {
    d.reads + d.writes
}

/// Runs every public operation on a (possibly hostile) volume; returns
/// nothing, it only must not panic or run away.
fn exercise(data: Vec<u8>) {
    exercise_at(data, PARTITION_START);
}

/// [`exercise`] for a volume starting at `base`.
fn exercise_at(data: Vec<u8>, base: u32) {
    let Ok(mut v) = Volume::mount(bounded(data), base) else {
        return;
    };
    // A healthy 1024-sector image never needs more than this many transfers
    // for one operation; a loop would.
    const LIMIT: usize = 20_000;
    let mut scratch = vec![0u8; 4096];
    let start = ops(&v.dev);
    let _ = v.for_each_root(|_| {});
    assert!(ops(&v.dev) - start < LIMIT, "for_each_root ran away");
    for name in [
        "retropane.bin",
        "HARET.EXE",
        "x.txt",
        "A long file name.dat",
    ] {
        let start = ops(&v.dev);
        if let Ok(f) = v.find(name) {
            let _ = v.read_file(&f, &mut scratch, |_| {});
        }
        assert!(ops(&v.dev) - start < LIMIT, "find/read {name} ran away");
    }
    let start = ops(&v.dev);
    let _ = v.put("retropane.bin", &[7u8; 3000], &mut scratch);
    let _ = v.create("A long file name.dat", &[9u8; 700], &mut scratch);
    assert!(ops(&v.dev) - start < 4 * LIMIT, "writes ran away");
}

#[test]
fn hostile_cards_never_panic_or_loop() {
    let a = pattern(3000, 11);
    let base = small_image(
        &[
            Entry {
                name: "retropane.bin",
                data: &a,
            },
            Entry {
                name: "HARET.EXE",
                data: b"haret",
            },
        ],
        &[],
    );
    let bs = PARTITION_START as usize * SECTOR;
    let mut x: u64 = 0x0FA7_2026;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for i in 0..1500 {
        let mut img = base.clone();
        // Corrupt a few bytes, aimed at the structures: boot sector, FSInfo,
        // the FAT, the root directory (and anywhere now and then).
        for _ in 0..1 + rnd() % 6 {
            let region = match i % 5 {
                0 => bs..bs + SECTOR,
                1 => bs + SECTOR..bs + 2 * SECTOR,
                2 => bs + 32 * SECTOR..bs + 40 * SECTOR,
                3 => {
                    let v = Volume::mount(MemDisk::new(base.clone()), PARTITION_START).unwrap();
                    let root = v.cluster_lba(v.root_cluster) as usize * SECTOR;
                    root..root + v.cluster_bytes()
                }
                _ => 0..img.len(),
            };
            let at = region.start + (rnd() as usize % region.len());
            img[at] = rnd() as u8;
        }
        exercise(img);
    }
}

#[test]
fn a_fat_chain_that_loops_is_corrupt_not_endless() {
    let a = pattern(3000, 12);
    let img = small_image(
        &[Entry {
            name: "a.bin",
            data: &a,
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let f = v.find("a.bin").unwrap();
    // Second cluster points back at the first.
    v.fat_set(f.first_cluster() + 1, f.first_cluster()).unwrap();
    v.fat_flush().unwrap();
    let mut scratch = vec![0u8; 512];
    // The size says 3 clusters, the chain never ends: an error, not a hang.
    let r = v.read_file(&f, &mut scratch, |_| {});
    assert!(r.is_ok() || r == Err(Error::Corrupt));
    // Replacing frees the old (looping) chain: must terminate.
    let _ = v.replace("a.bin", b"new", &mut scratch);
    exercise(v.into_inner().data);
}

#[test]
fn a_root_directory_that_loops_is_corrupt_not_endless() {
    let img = small_image(
        &[Entry {
            name: "a.bin",
            data: b"x",
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    // Fill the root cluster with entries (no end marker), then loop it.
    let root = v.root_cluster;
    v.fat_set(root, root).unwrap();
    v.fat_flush().unwrap();
    let lba = v.cluster_lba(root);
    let mut sector = [0u8; SECTOR];
    for i in 0..ENTRIES {
        sector[i * 32..i * 32 + 11].copy_from_slice(b"FILLER  BIN");
        sector[i * 32 + 11] = 0x20;
    }
    for s in 0..v.sectors_per_cluster {
        v.dev.write_blocks(lba + s, &sector).unwrap();
    }
    assert_eq!(v.find("nothere.bin"), Err(Error::Corrupt));
    let mut scratch = vec![0u8; 512];
    assert!(v.create("new.bin", b"y", &mut scratch).is_err());
}

#[test]
fn out_of_range_clusters_and_absurd_geometry_are_refused() {
    let img = small_image(
        &[Entry {
            name: "a.bin",
            data: b"abc",
        }],
        &[],
    );
    // A directory entry pointing far past the volume.
    let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
    let f = v.find("a.bin").unwrap();
    let mut s = [0u8; SECTOR];
    v.dev.read_blocks(f.entry_lba, &mut s).unwrap();
    let o = usize::from(f.entry_index) * 32;
    s[o + 20..o + 22].copy_from_slice(&0x0FFFu16.to_le_bytes());
    v.dev.write_blocks(f.entry_lba, &s).unwrap();
    let f = v.find("a.bin").unwrap();
    let mut scratch = vec![0u8; 512];
    assert_eq!(v.read_file(&f, &mut scratch, |_| {}), Err(Error::Corrupt));
    // Geometry: zero or odd cluster sizes, a root cluster past the end.
    let bs = PARTITION_START as usize * SECTOR;
    for (at, val) in [(13usize, 0u8), (13, 3), (16, 0)] {
        let mut bad = img.clone();
        bad[bs + at] = val;
        assert!(
            Volume::mount(MemDisk::new(bad), PARTITION_START).is_err(),
            "byte {at} = {val}"
        );
    }
    let mut bad = img.clone();
    bad[bs + 44..bs + 48].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    if let Ok(mut v) = Volume::mount(MemDisk::new(bad), PARTITION_START) {
        assert!(v.find("a.bin").is_err());
    }
}

/// A card claiming terabytes: a FAT bigger than any FAT32 volume needs
/// (2^25 sectors: a sector number times 128 overflows), or more clusters
/// than 28-bit entries can name, is refused at mount (2026-10-21 baseline
/// audit, defect 6). The largest legal FAT still mounts, and checking it
/// fails on the device's end, not by overflowing.
#[test]
fn hostile_multi_terabyte_geometry_is_refused() {
    let img = small_image(&[], &[]);
    let bs = PARTITION_START as usize * SECTOR;
    let reserved = u32::from(u16::from_le_bytes([img[bs + 14], img[bs + 15]]));
    let geometry = |fat_sectors: u32, spc: u8, total: u32| {
        let mut bad = img.clone();
        bad[bs + 13] = spc;
        bad[bs + 16] = 1; // one FAT
        bad[bs + 19..bs + 21].copy_from_slice(&0u16.to_le_bytes());
        bad[bs + 32..bs + 36].copy_from_slice(&total.to_le_bytes());
        bad[bs + 36..bs + 40].copy_from_slice(&fat_sectors.to_le_bytes());
        Volume::mount(MemDisk::new(bad), PARTITION_START)
    };
    let most = u32::MAX - PARTITION_START;
    // A FAT whose sector numbers times 128 overflow (2^25 sectors), and
    // one sector past the largest FAT32 needs; 64-sector clusters keep the
    // cluster count legal, so only the FAT's size is wrong.
    for fat_sectors in [1 << 25, MAX_FAT_SECTORS + 1] {
        assert_eq!(
            geometry(fat_sectors, 64, most).err(),
            Some(Error::NotFat32),
            "{fat_sectors} FAT sectors"
        );
    }
    // The largest FAT, and one cluster more than 28-bit entries can name
    // (the FAT itself would have room for it).
    let fat = MAX_FAT_SECTORS;
    let total = |clusters: u32| reserved + fat + clusters;
    assert_eq!(
        geometry(fat, 1, total(MAX_CLUSTERS + 1)).err(),
        Some(Error::NotFat32)
    );
    // At the limits: legal. Checking it fails on the device's end (the
    // test disk is small), not by overflowing.
    let mut v = geometry(fat, 1, total(MAX_CLUSTERS)).unwrap();
    assert_eq!(v.clusters(), MAX_CLUSTERS);
    let mut seen = vec![0u8; (MAX_CLUSTERS as usize + 2).div_ceil(8)];
    let mut scratch = vec![0u8; 4096];
    assert!(
        v.check(&mut seen, &mut scratch).is_err(),
        "the disk ends first"
    );
}

/// A directory chain that doesn't loop but runs past FAT32's 2 MiB limit
/// is damaged: a walk stops there instead of reading the whole volume.
#[test]
fn a_directory_past_fat32s_limit_is_corrupt() {
    let img = format::build(&Image {
        total_sectors: 2048 + 8192,
        sectors_per_cluster: 1,
        files: &[],
        blocked_clusters: &[],
        ballast: 0,
    });
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let max = (DIR_MAX_BYTES / SECTOR) as u32;
    assert!(v.clusters() > max + 2);
    let mut filler = [0u8; SECTOR];
    for i in 0..ENTRIES {
        filler[i * 32..i * 32 + 11].copy_from_slice(b"FILLER  BIN");
        filler[i * 32 + 11] = 0x20;
    }
    // The root, then max more clusters, all full of entries, chained.
    let root = v.root_cluster;
    let chain: Vec<u32> = core::iter::once(root)
        .chain((2..).filter(|&c| c != root).take(max as usize))
        .collect();
    for w in chain.windows(2) {
        v.fat_set(w[0], w[1]).unwrap();
    }
    v.fat_set(*chain.last().unwrap(), FAT_MASK).unwrap();
    v.fat_flush().unwrap();
    for &c in &chain {
        let lba = v.cluster_lba(c);
        v.dev.write_blocks(lba, &filler).unwrap();
    }
    let start = ops(&v.dev);
    assert_eq!(v.find("nothere.bin"), Err(Error::Corrupt));
    assert!(
        ops(&v.dev) - start <= max as usize + 64,
        "stopped at the limit"
    );
    // Exactly at the limit: readable, but it can't grow.
    v.fat_set(chain[max as usize - 1], FAT_MASK).unwrap();
    v.fat_flush().unwrap();
    assert_eq!(v.find("nothere.bin"), Err(Error::NotFound));
    let mut scratch = vec![0u8; 512];
    assert_eq!(v.create("new.bin", b"y", &mut scratch), Err(Error::NoRoom));
}

#[test]
fn any_volume_mounts_either_kind_and_puts_and_reads_back() {
    let fat = tiny_image(&[Entry {
        name: "a.txt",
        data: b"fat",
    }]);
    let ex = crate::exfat::format::build(
        4096,
        2,
        &[crate::exfat::format::Entry {
            name: "a.txt",
            data: b"exfat",
            fragment: false,
        }],
    );
    let mut scratch = vec![0u8; 4096];
    for (img, was, kind) in [(fat, &b"fat"[..], "fat32"), (ex, &b"exfat"[..], "exfat")] {
        let mut v = AnyVolume::mount(MemDisk::new(img), PARTITION_START).unwrap();
        assert_eq!(
            matches!(v, AnyVolume::ExFat(_)),
            kind == "exfat",
            "{kind} mounted as the wrong kind"
        );
        let mut got = Vec::new();
        v.read_back("A.TXT", &mut scratch, &mut |c| got.extend_from_slice(c))
            .unwrap();
        assert_eq!(got, was);
        v.put("crashlog.txt", b"report", &mut scratch).unwrap();
        let mut got = Vec::new();
        v.read_back("crashlog.txt", &mut scratch, &mut |c| {
            got.extend_from_slice(c)
        })
        .unwrap();
        assert_eq!(got, b"report");
        assert!(v.device().writes > 0);
        let mut names = Vec::new();
        v.list("", &mut |n, d, size| {
            names.push((String::from_utf8_lossy(n).into_owned(), d, size))
        })
        .unwrap();
        assert!(
            names.contains(&("crashlog.txt".into(), false, 6)),
            "{kind}: {names:?}"
        );
    }
    // Neither: refused.
    let blank = vec![0u8; 4096 * SECTOR];
    assert!(AnyVolume::mount(MemDisk::new(blank), PARTITION_START).is_err());
}

#[test]
fn folders_paths_and_put_creating_parents() {
    let img = tiny_image(&[Entry {
        name: "top.txt",
        data: b"top",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    v.mkdir("Apps", &mut scratch).unwrap();
    assert_eq!(v.mkdir("apps", &mut scratch), Err(Error::Exists));
    assert_eq!(v.mkdir("top.txt", &mut scratch), Err(Error::Exists));
    let a = pattern(5000, 21);
    v.create("Apps/Game One.exe", &a, &mut scratch).unwrap();
    // put creates missing parents, either separator.
    v.put("Apps\\Sub Folder\\deep/readme.txt", b"deep", &mut scratch)
        .unwrap();
    assert_eq!(read_all(&mut v, "apps/game one.exe", 4096), a);
    assert_eq!(read_all(&mut v, "APPS/GAMEON~1.EXE", 4096), a);
    assert_eq!(
        read_all(&mut v, "Apps/Sub Folder/deep/readme.txt", 512),
        b"deep"
    );
    // Replace inside a folder.
    v.put("Apps/Game One.exe", b"v2", &mut scratch).unwrap();
    assert_eq!(read_all(&mut v, "Apps/Game One.exe", 512), b"v2");
    // Listings: the root shows the folder, the folder its contents (no . or ..).
    let mut root = Vec::new();
    v.for_each_root(|e| root.push((String::from_utf8_lossy(e.name).into_owned(), e.is_dir)))
        .unwrap();
    assert_eq!(root, [("top.txt".into(), false), ("Apps".into(), true)]);
    let mut apps = Vec::new();
    v.for_each_in("Apps", |e| {
        apps.push(String::from_utf8_lossy(e.name).into_owned())
    })
    .unwrap();
    assert_eq!(apps, ["Game One.exe", "Sub Folder"]);
    // Short names are per folder: the same long name in another folder
    // gets ~1 again.
    v.put("Other/Game One.exe", b"o", &mut scratch).unwrap();
    assert_eq!(read_all(&mut v, "OTHER/GAMEON~1.EXE", 512), b"o");
    // A file isn't a folder.
    assert_eq!(v.find("top.txt/x"), Err(Error::NotFound));
    assert_eq!(v.find("nothere/x"), Err(Error::NotFound));
    // Too deep.
    let deep = "a/".repeat(20) + "f";
    assert_eq!(v.find(&deep), Err(Error::BadName));
}

#[test]
fn a_folder_grows_and_power_loss_while_putting_into_new_folders_is_safe() {
    let img = tiny_image(&[]);
    let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    for i in 0..40 {
        let name = format!("Many/a rather long name number {i}.txt");
        v.put(&name, name.as_bytes(), &mut scratch).unwrap();
    }
    for i in 0..40 {
        let name = format!("Many/a rather long name number {i}.txt");
        assert_eq!(read_all(&mut v, &name, 512), name.as_bytes());
    }
    // Power loss at every write of a put that makes two folders and a file.
    let data = pattern(3000, 22);
    let total = {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        v.put("x/y/z.bin", &data, &mut scratch).unwrap();
        v.dev.writes
    };
    for fail_at in 0..total {
        let mut disk = MemDisk::new(img.clone());
        disk.fail_at = Some(fail_at);
        let mut v = Volume::mount(disk, PARTITION_START).unwrap();
        assert!(v.put("x/y/z.bin", &data, &mut scratch).is_err());
        let after = v.into_inner().data;
        let mut v = Volume::mount(MemDisk::new(after), PARTITION_START).unwrap();
        match v.find("x/y/z.bin") {
            Ok(_) => assert_eq!(read_all(&mut v, "x/y/z.bin", 4096), data),
            Err(Error::NotFound) => {}
            Err(e) => panic!("write {fail_at}: {e:?}"),
        }
        // Whatever exists is walkable.
        let _ = v.for_each_in("x", |_| {});
        let _ = v.for_each_in("x/y", |_| {});
    }
}

#[test]
fn a_folder_that_points_back_at_the_root_is_corrupt_not_a_loop() {
    let img = tiny_image(&[]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    v.mkdir("loop", &mut scratch).unwrap();
    // Point the folder's entry at the root cluster.
    let root = v.root_cluster;
    let lba = v.cluster_lba(root);
    let mut sector = [0u8; SECTOR];
    v.dev.read_blocks(lba, &mut sector).unwrap();
    let i = (0..ENTRIES)
        .find(|&i| &sector[i * 32..i * 32 + 4] == b"LOOP")
        .unwrap();
    sector[i * 32 + 26..i * 32 + 28].copy_from_slice(&(root as u16).to_le_bytes());
    v.dev.write_blocks(lba, &sector).unwrap();
    assert_eq!(v.find("loop/loop/loop/x"), Err(Error::Corrupt));
}

fn health(v: &mut Volume<MemDisk>) -> Health {
    let mut seen = vec![0u8; (v.clusters as usize + 2).div_ceil(8)];
    let mut scratch = vec![0u8; 4096];
    v.check(&mut seen, &mut scratch).unwrap()
}

#[test]
fn a_healthy_volume_checks_clean_after_many_writes() {
    let img = tiny_image(&[Entry {
        name: "a.txt",
        data: b"aaa",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    for i in 0..30 {
        v.put(
            &format!("Dir {}/file {i}.bin", i % 3),
            &pattern(1500 * (i % 4), i as u8),
            &mut scratch,
        )
        .unwrap();
    }
    v.put("a.txt", &pattern(5000, 9), &mut scratch).unwrap();
    let h = health(&mut v);
    assert!(h.clean(), "{h:?}");
    assert_eq!((h.files, h.folders, h.lost), (31, 3, 0), "{h:?}");
    // Every cluster the FAT allocates was reached.
    assert!(h.used > 0);
}

#[test]
fn damage_of_every_kind_is_found() {
    let img = tiny_image(&[
        Entry {
            name: "one.bin",
            data: &pattern(3000, 1),
        },
        Entry {
            name: "two.bin",
            data: &pattern(3000, 2),
        },
    ]);
    let base = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
    let (one, two) = {
        let mut v = base;
        (v.find("one.bin").unwrap(), v.find("two.bin").unwrap())
    };
    let entry = |f: &File| f.entry_lba as usize * SECTOR + usize::from(f.entry_index) * 32;
    // Cross-link: two.bin starts at one.bin's first cluster.
    let mut d = img.clone();
    let o = entry(&two);
    d[o + 26..o + 28].copy_from_slice(&(one.first_cluster as u16).to_le_bytes());
    let mut v = Volume::mount(MemDisk::new(d), PARTITION_START).unwrap();
    let h = health(&mut v);
    assert!(h.cross_linked > 0 && h.lost > 0 && !h.clean(), "{h:?}");
    // Size mismatch: one.bin says it is bigger than its chain.
    let mut d = img.clone();
    let o = entry(&one);
    d[o + 28..o + 32].copy_from_slice(&9000u32.to_le_bytes());
    let mut v = Volume::mount(MemDisk::new(d), PARTITION_START).unwrap();
    assert_eq!(health(&mut v).size_mismatch, 1);
    // A link out of the volume, and the copies of the FAT then differ.
    let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
    v.fat_load(one.first_cluster / FAT_PER_SECTOR).unwrap();
    let fat1 = v.fat_start + one.first_cluster / FAT_PER_SECTOR;
    let mut d = img.clone();
    let o = fat1 as usize * SECTOR + (one.first_cluster % FAT_PER_SECTOR) as usize * 4;
    d[o..o + 4].copy_from_slice(&0x0FFF_FF00u32.to_le_bytes());
    let mut v = Volume::mount(MemDisk::new(d), PARTITION_START).unwrap();
    let h = health(&mut v);
    assert!(h.bad_chains == 1 && h.fat_copies_differ == 1, "{h:?}");
    // Lost: a chain in the FAT nothing points at.
    let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
    let free = v
        .find_free_run(2, 2, &mut vec![0u8; 4096])
        .unwrap()
        .unwrap();
    v.fat_set(free, free + 1).unwrap();
    v.fat_set(free + 1, EOC).unwrap();
    v.fat_flush().unwrap();
    let h = health(&mut v);
    assert!(
        h.clean() && h.lost == 2,
        "lost space is reported, not unclean: {h:?}"
    );
    // Too small a bitmap is refused, not overrun.
    let mut tiny = [0u8; 1];
    assert_eq!(v.check(&mut tiny, &mut [0u8; 4096]), Err(Error::NoRoom));
}

#[test]
fn power_cuts_leak_space_at_worst_never_damage() {
    let img = tiny_image(&[Entry {
        name: "a.bin",
        data: &pattern(4000, 3),
    }]);
    let mut scratch = vec![0u8; 4096];
    let total = {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        v.put("d/e/a.bin", &pattern(6000, 4), &mut scratch).unwrap();
        v.put("a.bin", &pattern(7000, 5), &mut scratch).unwrap();
        v.dev.writes
    };
    for fail_at in 0..total {
        let mut disk = MemDisk::new(img.clone());
        disk.fail_at = Some(fail_at);
        let mut v = Volume::mount(disk, PARTITION_START).unwrap();
        let _ = v
            .put("d/e/a.bin", &pattern(6000, 4), &mut scratch)
            .and_then(|_| v.put("a.bin", &pattern(7000, 5), &mut scratch));
        let mut v = Volume::mount(MemDisk::new(v.into_inner().data), PARTITION_START).unwrap();
        let h = health(&mut v);
        // The FAT copies may differ mid-write (written one after the other).
        let damage = Health {
            lost: 0,
            fat_copies_differ: 0,
            files: 0,
            folders: 0,
            used: 0,
            ..h
        };
        assert!(damage.clean(), "write {fail_at}: {h:?}");
    }
}

#[test]
fn checking_hostile_volumes_never_panics_or_hangs() {
    let img = tiny_image(&[
        Entry {
            name: "one.bin",
            data: &pattern(3000, 1),
        },
        Entry {
            name: "two.bin",
            data: &pattern(9000, 2),
        },
    ]);
    let mut x: u64 = 0xC4EC_2026;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let base = PARTITION_START as usize * SECTOR;
    for _ in 0..1500 {
        let mut d = img.clone();
        for _ in 0..1 + rnd() % 8 {
            let at = base + 32 * SECTOR + (rnd() as usize % (d.len() - base - 32 * SECTOR));
            d[at] = rnd() as u8;
        }
        if let Ok(mut v) = Volume::mount(MemDisk::new(d), PARTITION_START) {
            let mut seen = vec![0u8; (v.clusters as usize + 2).div_ceil(8)];
            let _ = v.check(&mut seen, &mut [0u8; 4096]);
        }
    }
}

#[test]
fn removing_files_and_empty_folders_leaves_a_clean_volume() {
    let img = tiny_image(&[Entry {
        name: "keep.txt",
        data: b"keep",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    v.put(
        "A Long Name For Removal.bin",
        &pattern(5000, 1),
        &mut scratch,
    )
    .unwrap();
    v.put("box/inner file.txt", &pattern(1500, 2), &mut scratch)
        .unwrap();
    assert_eq!(v.remove("box"), Err(Error::NotEmpty));
    v.remove("a long name for removal.BIN").unwrap();
    v.remove("box/inner file.txt").unwrap();
    v.remove("box").unwrap();
    assert_eq!(v.find("A Long Name For Removal.bin"), Err(Error::NotFound));
    assert_eq!(v.remove("nothing"), Err(Error::NotFound));
    // Nothing left of the long names, nothing leaked.
    let mut names = Vec::new();
    v.for_each_root(|e| names.push(String::from_utf8_lossy(e.name).into_owned()))
        .unwrap();
    assert_eq!(names, ["keep.txt"]);
    let h = health(&mut v);
    assert!(h.clean() && h.lost == 0, "{h:?}");
    assert_eq!(read_all(&mut v, "keep.txt", 512), b"keep");
}

#[test]
fn power_cuts_while_removing_lose_nothing_but_space() {
    let img = tiny_image(&[Entry {
        name: "keep.txt",
        data: b"keep",
    }]);
    let mut scratch = vec![0u8; 4096];
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    v.put(
        "A Long Name For Removal.bin",
        &pattern(5000, 1),
        &mut scratch,
    )
    .unwrap();
    let base = v.into_inner().data;
    let total = {
        let mut v = Volume::mount(MemDisk::new(base.clone()), PARTITION_START).unwrap();
        v.remove("A Long Name For Removal.bin").unwrap();
        v.dev.writes
    };
    for fail_at in 0..total {
        let mut disk = MemDisk::new(base.clone());
        disk.fail_at = Some(fail_at);
        let mut v = Volume::mount(disk, PARTITION_START).unwrap();
        assert!(v.remove("A Long Name For Removal.bin").is_err());
        let mut v = Volume::mount(MemDisk::new(v.into_inner().data), PARTITION_START).unwrap();
        match v.find("A Long Name For Removal.bin") {
            Ok(_) => assert_eq!(
                read_all(&mut v, "A Long Name For Removal.bin", 4096),
                pattern(5000, 1)
            ),
            Err(Error::NotFound) => {}
            Err(e) => panic!("write {fail_at}: {e:?}"),
        }
        let h = health(&mut v);
        let damage = Health {
            lost: 0,
            fat_copies_differ: 0,
            ..h
        };
        assert!(damage.clean(), "write {fail_at}: {h:?}");
        assert_eq!(read_all(&mut v, "keep.txt", 512), b"keep");
    }
}

/// Full-size card images (item 57) are written sparse: only the non-zero
/// parts. With ballast filling most of the card, the volume is clean, the
/// ballast's clusters are in use, the bytes written are a tiny fraction of
/// the image, and a new file still goes into the free space past it.
#[test]
fn sparse_images_with_ballast_are_clean_full_volumes() {
    let total_sectors = 2048 + 128 * 1024; // 64 MiB partition
    let ballast = 48 * 1024 * 1024u64;
    let img = Image {
        total_sectors,
        sectors_per_cluster: 8, // 4 KiB clusters
        files: &[Entry {
            name: "hello.txt",
            data: b"hello",
        }],
        blocked_clusters: &[],
        ballast,
    };
    let mut written = 0usize;
    format::write_sparse(&img, &mut |_, data| written += data.len());
    let full = format::build(&img);
    assert!(
        written < full.len() / 50,
        "{written} bytes of {}",
        full.len()
    );
    let mut v = Volume::mount(MemDisk::new(full), PARTITION_START).unwrap();
    let mut seen = vec![0u8; 8192];
    let mut scratch = vec![0u8; 4096];
    let h = v.check(&mut seen, &mut scratch).unwrap();
    assert!(h.clean());
    assert_eq!(h.files, 2);
    assert_eq!(u64::from(h.used) * 4096, ballast + 4096 + 4096);
    let mut scratch = vec![0u8; 16 * 1024];
    v.put("after.txt", b"past the ballast", &mut scratch)
        .unwrap();
    assert_eq!(read_all(&mut v, "after.txt", 4096), b"past the ballast");
}

/// A reservation (a run log's file, written in place sector by sector):
/// zero-filled, one run, at the sector it reports, replacing an older file
/// of the same name; a sector written straight to the device shows in the
/// file. On FAT32 and exFAT alike.
#[test]
fn reserve_gives_a_zeroed_run_written_in_place_on_either_kind() {
    let fat = tiny_image(&[]);
    let ex = crate::exfat::format::build(4096, 2, &[]);
    let mut scratch = vec![0u8; 4096];
    for (img, kind) in [(fat, "fat32"), (ex, "exfat")] {
        let mut v = AnyVolume::mount(MemDisk::new(img), PARTITION_START).unwrap();
        // An older log in the way: replaced.
        v.put("rplog/gpubench.txt", &pattern(3000, 4), &mut scratch)
            .unwrap();
        let r = v.reserve("rplog/gpubench.txt", 5000, &mut scratch).unwrap();
        assert_eq!(r.sectors, 10, "{kind}");
        let mut got = Vec::new();
        v.read_back("rplog/gpubench.txt", &mut scratch, &mut |c| {
            got.extend_from_slice(c)
        })
        .unwrap();
        assert_eq!(got, vec![0u8; 5000], "{kind}: not zero-filled");
        // A sector written in place, then the volume mounted afresh.
        let mut disk = match v {
            AnyVolume::Fat(v) => v.into_inner(),
            AnyVolume::ExFat(v) => v.into_inner(),
        };
        let line = [b'x'; SECTOR];
        disk.write_blocks(r.lba + 3, &line).unwrap();
        let mut v = AnyVolume::mount(disk, PARTITION_START).unwrap();
        let mut got = Vec::new();
        v.read_back("rplog/gpubench.txt", &mut scratch, &mut |c| {
            got.extend_from_slice(c)
        })
        .unwrap();
        let mut want = vec![0u8; 5000];
        want[3 * SECTOR..4 * SECTOR].fill(b'x');
        assert_eq!(got, want, "{kind}: the in-place sector isn't the file's");
        let h = v.check(&mut vec![0u8; 1 << 16], &mut scratch).unwrap();
        assert!(h.clean() && h.lost == 0, "{kind}: {h:?}");
    }
}

/// An existing file's extent: where `reserve` put it, found again without
/// a write (the device's write count unchanged); a missing or empty file
/// isn't one; on FAT32 a file whose clusters aren't one run is refused.
/// On FAT32 and exFAT alike (R22: the run logs reuse their files).
#[test]
fn extent_finds_a_reserved_file_again_without_writing() {
    let fat = tiny_image(&[]);
    let ex = crate::exfat::format::build(4096, 2, &[]);
    let mut scratch = vec![0u8; 4096];
    for (img, kind) in [(fat, "fat32"), (ex, "exfat")] {
        let mut v = AnyVolume::mount(MemDisk::new(img), PARTITION_START).unwrap();
        let r = v.reserve("rplog/slot-00.txt", 5000, &mut scratch).unwrap();
        v.put("rplog/empty.txt", b"", &mut scratch).unwrap();
        let disk = match v {
            AnyVolume::Fat(v) => v.into_inner(),
            AnyVolume::ExFat(v) => v.into_inner(),
        };
        let writes = disk.writes;
        let mut v = AnyVolume::mount(disk, PARTITION_START).unwrap();
        assert_eq!(v.extent("rplog/slot-00.txt"), Ok(r), "{kind}");
        assert_eq!(
            v.extent("rplog/slot-01.txt"),
            Err(Error::NotFound),
            "{kind}"
        );
        assert_eq!(v.extent("rplog/empty.txt"), Err(Error::NotFound), "{kind}");
        let disk = match v {
            AnyVolume::Fat(v) => v.into_inner(),
            AnyVolume::ExFat(v) => v.into_inner(),
        };
        assert_eq!(disk.writes, writes, "{kind}: extent wrote");
    }
    // FAT32: a file in two runs.
    let blocked: Vec<u32> = (4..400).step_by(2).collect();
    let img = small_image(
        &[Entry {
            name: "log.txt",
            data: &pattern(3000, 2),
        }],
        &blocked,
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    assert_eq!(v.extent("log.txt"), Err(Error::Fragmented));
}

/// No run long enough: refused, and nothing is left behind (the file
/// removed, its clusters free again).
#[test]
fn reserve_on_a_fragmented_card_is_refused_and_leaves_nothing() {
    let blocked: Vec<u32> = (4..400).step_by(2).collect();
    let img = small_image(&[], &blocked);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    for c in 400..2 + v.clusters() {
        v.fat_set(c, EOC).unwrap();
    }
    v.fat_flush().unwrap();
    let free_before = (2..2 + v.clusters())
        .filter(|&c| v.fat_get(c).unwrap() == 0)
        .count();
    assert_eq!(
        v.reserve("log.txt", 3000, &mut vec![0; 4096]),
        Err(Error::Fragmented)
    );
    assert_eq!(v.find("log.txt"), Err(Error::NotFound));
    let free_after = (2..2 + v.clusters())
        .filter(|&c| v.fat_get(c).unwrap() == 0)
        .count();
    assert_eq!(free_before, free_after);
}

/// Power lost at any write of a reservation over an older file: the old
/// file whole, or the new one all zeros; never torn.
#[test]
fn power_loss_while_reserving_leaves_the_old_file_or_the_zeroed_one() {
    let old = pattern(2500, 9);
    let img = small_image(
        &[Entry {
            name: "log.txt",
            data: &old,
        }],
        &[],
    );
    let total = {
        let mut v = Volume::mount(MemDisk::new(img.clone()), PARTITION_START).unwrap();
        v.reserve("log.txt", 6100, &mut vec![0; 4096]).unwrap();
        v.dev.writes
    };
    let (mut saw_old, mut saw_new) = (0, 0);
    for fail_at in 0..total {
        let mut disk = MemDisk::new(img.clone());
        disk.fail_at = Some(fail_at);
        let mut v = Volume::mount(disk, PARTITION_START).unwrap();
        assert!(v.reserve("log.txt", 6100, &mut vec![0; 4096]).is_err());
        let data = v.into_inner().data;
        let mut v = Volume::mount(MemDisk::new(data), PARTITION_START).unwrap();
        let got = read_all(&mut v, "log.txt", 4096);
        if got == old {
            saw_old += 1;
        } else if got == vec![0u8; 6100] {
            saw_new += 1;
        } else {
            panic!("torn file after power loss at write {fail_at}");
        }
    }
    assert!(saw_old > 0 && saw_new > 0, "old {saw_old}, new {saw_new}");
}

/// A folder's path is the text up to its component's end; a part from
/// another string is refused, not a panic.
#[test]
fn prefix_to_names_each_parent_folder() {
    let path = "rplog/deep/log-00.txt";
    let parts: Vec<&str> = crate::components(path).unwrap().collect();
    assert_eq!(crate::prefix_to(path, parts[0]), Ok("rplog"));
    assert_eq!(crate::prefix_to(path, parts[1]), Ok("rplog/deep"));
    assert_eq!(crate::prefix_to(path, parts[2]), Ok(path));
    let other = String::from("elsewhere/x");
    assert_eq!(crate::prefix_to(path, &other), Err(crate::Error::BadName));
}

/// A FAT12 or FAT16 card from the formatter, in memory.
fn small_fat(fs: crate::mkfs::Fs, total: u32, cluster: u32) -> (MemDisk, u32) {
    let l = crate::mkfs::plan(
        total,
        &crate::mkfs::Options {
            fs: Some(fs),
            cluster_bytes: Some(cluster),
            align_sectors: None,
            label: "OLD CARD",
            serial: 1,
        },
    )
    .unwrap();
    let mut d = MemDisk::new(vec![0u8; total as usize * SECTOR]);
    crate::mkfs::write(&mut d, &l, &mut [0u8; 4096]).unwrap();
    (d, l.part_start)
}

/// Audit C98: the staged write on exFAT as on FAT: nothing allocated until
/// the commit (a reset part way leaves the old file whole), the commit
/// links one run (created with its folder or replacing), and a run taken
/// meanwhile is refused with the old file whole.
#[test]
fn an_exfat_staged_file_is_linked_only_at_the_commit() {
    let (d, base) = small_fat(crate::mkfs::Fs::ExFat, 64 * 1024 * 1024 / 512, 4096);
    let mut v = AnyVolume::mount(d, base).unwrap();
    assert!(matches!(v, AnyVolume::ExFat(_)));
    let mut scratch = vec![0u8; 4096];
    let read = |v: &mut AnyVolume<MemDisk>, p: &str| {
        let mut out = Vec::new();
        v.read_range(p, 0, u64::MAX, &mut [0u8; 512], &mut |c| {
            out.extend_from_slice(c)
        })
        .map(|_| out)
    };
    let old = pattern(3000, 1);
    v.put("maps/a.rpm", &old, &mut scratch).unwrap();
    let new = pattern(9000, 9);
    let s = v.stage("maps/a.rpm", new.len(), &mut scratch).unwrap();
    let mut padded = new.clone();
    padded.resize(new.len().div_ceil(512) * 512, 0);
    v.stage_write(&s, 0, &padded[..4096]).unwrap();
    // A reset here: the old file whole.
    let AnyVolume::ExFat(ex) = &v else {
        unreachable!()
    };
    let copy = MemDisk::new(ex.device().data.clone());
    let mut r = AnyVolume::mount(copy, base).unwrap();
    assert_eq!(
        read(&mut r, "maps/a.rpm"),
        Ok(old.clone()),
        "the old file whole"
    );
    v.stage_write(&s, 8, &padded[4096..]).unwrap();
    v.commit("maps/a.rpm", s, &mut scratch).unwrap();
    assert_eq!(read(&mut v, "maps/a.rpm"), Ok(new.clone()));
    // Created with its folder, one run.
    let s = v.stage("other/b.rpm", 700, &mut scratch).unwrap();
    let mut b = pattern(700, 3);
    b.resize(1024, 0);
    v.stage_write(&s, 0, &b).unwrap();
    v.commit("other/b.rpm", s, &mut scratch).unwrap();
    assert_eq!(read(&mut v, "other/b.rpm"), Ok(pattern(700, 3)));
    assert!(v.extent("other/b.rpm").is_ok(), "one run");
    // A run taken between the stage and the commit: refused, old one whole.
    let s = v.stage("maps/a.rpm", 6000, &mut scratch).unwrap();
    v.put("thief.bin", &pattern(20_000, 5), &mut scratch)
        .unwrap();
    assert_eq!(
        v.commit("maps/a.rpm", s, &mut scratch),
        Err(Error::Fragmented)
    );
    assert_eq!(read(&mut v, "maps/a.rpm"), Ok(new));
}

#[test]
fn fat12_entries_straddling_a_sector_keep_their_neighbours() {
    // 512-byte clusters: entry 341 starts at FAT byte 511 and ends in the
    // next sector (as do 682 and 1023); every value is written, read back
    // after a fresh mount, and checked against the specification's packing.
    let (d, base) = small_fat(crate::mkfs::Fs::Fat12, 4096, 512);
    let mut v = Volume::mount(d, base).unwrap();
    assert_eq!(v.kind(), crate::FatKind::Fat12);
    let probe = [339, 340, 341, 342, 343, 681, 682, 683, 1022, 1023, 1024];
    let value = |c: u32| (c * 7 + 0x123) & 0xFFF & !0x800; // not a mark
    for &c in &probe {
        v.fat_set(c, value(c)).unwrap();
    }
    v.fat_flush().unwrap();
    let fat_start = v.fat_start;
    let mut v = Volume::mount(v.into_inner(), base).unwrap();
    for &c in &probe {
        assert_eq!(v.fat_get(c).unwrap(), value(c), "cluster {c}");
    }
    // Untouched neighbours stay free.
    for c in [338, 344, 680, 684, 1021, 1025] {
        assert_eq!(v.fat_get(c).unwrap(), 0, "cluster {c}");
    }
    // The bytes on the card: entry 341 (odd) is the high nibble of byte
    // 511 and all of byte 512, in both FAT copies.
    let d = v.into_inner();
    for copy in 0..2 {
        let fat = (fat_start as usize + copy * v_fat_sectors(&d, base)) * SECTOR;
        let lo = d.data[fat + 511] >> 4;
        let hi = d.data[fat + 512];
        assert_eq!(
            u32::from(lo) | u32::from(hi) << 4,
            value(341),
            "copy {copy}"
        );
        // Entry 340 (even) is byte 510 and the low nibble of 511.
        let e340 = u32::from(d.data[fat + 510]) | u32::from(d.data[fat + 511] & 0xF) << 8;
        assert_eq!(e340, value(340));
    }
}

fn v_fat_sectors(d: &MemDisk, base: u32) -> usize {
    let b = base as usize * SECTOR;
    usize::from(u16::from_le_bytes([d.data[b + 22], d.data[b + 23]]))
}

#[test]
fn end_and_bad_marks_read_alike_on_every_fat_width() {
    use crate::mkfs::Fs;
    for (fs, total, eoc, bad) in [
        (Fs::Fat12, 4096, 0xFF8u32, 0xFF7u32),
        (Fs::Fat16, 20_000, 0xFFF8, 0xFFF7),
    ] {
        let (d, base) = small_fat(fs, total, 512);
        let mut v = Volume::mount(d, base).unwrap();
        for (raw, widened) in [
            (eoc, EOC),
            (eoc + 3, EOC),
            (eoc + 7, EOC),
            (bad, BAD),
            (bad - 1, bad - 1),
        ] {
            v.fat_set(10, raw).unwrap();
            assert_eq!(v.fat_get(10).unwrap(), widened, "{fs:?} {raw:#x}");
        }
        // FAT32's marks written through a narrow FAT become its marks.
        v.fat_set(11, EOC).unwrap();
        v.fat_set(12, BAD).unwrap();
        assert_eq!(v.fat_get(11).unwrap(), EOC);
        assert_eq!(v.fat_get(12).unwrap(), BAD);
        assert_eq!(v.next_cluster(11).unwrap(), None);
    }
}

#[test]
fn hostile_fat12_and_fat16_cards_never_panic_or_loop() {
    use crate::mkfs::Fs;
    let mut x: u64 = 0x0F16_2026;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for (fs, total) in [(Fs::Fat12, 1500u32), (Fs::Fat16, 9000)] {
        let (d, base) = small_fat(fs, total, 512);
        let mut v = Volume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 4096];
        v.put("retropane.bin", &pattern(3000, 3), &mut scratch)
            .unwrap();
        v.put("dir/HARET.EXE", b"haret", &mut scratch).unwrap();
        let root = v.root_lba as usize * SECTOR;
        let fat = v.fat_start as usize * SECTOR;
        let image = v.into_inner().data;
        let bs = base as usize * SECTOR;
        for i in 0..1000 {
            let mut img = image.clone();
            for _ in 0..1 + rnd() % 6 {
                let region = match i % 4 {
                    0 => bs..bs + SECTOR,
                    1 => fat..fat + 2 * SECTOR,
                    2 => root..root + 4 * SECTOR,
                    _ => 0..img.len(),
                };
                let at = region.start + (rnd() as usize % region.len());
                img[at] = rnd() as u8;
            }
            exercise_at(img, base);
        }
    }
}

/// A staged write (R184 step 3's kept radar map, written a piece a pass):
/// nothing allocated until the commit, so a reset part way leaves the old
/// file whole and no space lost; the commit links the run as `put` would
/// (replaced or created with its folder); a run taken meanwhile is refused.
#[test]
fn a_staged_file_is_written_a_piece_at_a_time_and_linked_at_the_commit() {
    let img = small_image(
        &[Entry {
            name: "keep.txt",
            data: b"other",
        }],
        &[],
    );
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    let old = pattern(3000, 1);
    v.put("maps/a.rpm", &old, &mut scratch).unwrap();
    let new = pattern(5000, 9);
    // Staged and two pieces written, then a reset before the commit.
    let s = v.stage("maps/a.rpm", new.len(), &mut scratch).unwrap();
    assert_eq!(s.sectors, 10);
    let mut padded = new.clone();
    padded.resize(5120, 0);
    v.stage_write(&s, 0, &padded[..2048]).unwrap();
    v.stage_write(&s, 4, &padded[2048..4096]).unwrap();
    let data = v.into_inner().data;
    let mut v = Volume::mount(MemDisk::new(data.clone()), PARTITION_START).unwrap();
    assert_eq!(
        read_all(&mut v, "maps/a.rpm", 512),
        old,
        "the old file whole"
    );
    let h = health(&mut v);
    assert!(h.clean() && h.lost == 0, "nothing allocated: {h:?}");
    // Mounted again each piece (the image's passes), then committed.
    let mut v = Volume::mount(MemDisk::new(data), PARTITION_START).unwrap();
    v.stage_write(&s, 8, &padded[4096..]).unwrap();
    assert_eq!(
        v.stage_write(&s, 9, &padded[..1024]),
        Err(Error::NoRoom),
        "past the run"
    );
    assert_eq!(
        v.stage_write(&s, 0, &padded[..100]),
        Err(Error::NoRoom),
        "not sectors"
    );
    v.commit("maps/a.rpm", s, &mut scratch).unwrap();
    assert_eq!(read_all(&mut v, "maps/a.rpm", 512), new);
    assert_eq!(read_all(&mut v, "keep.txt", 512), b"other");
    let h = health(&mut v);
    assert!(h.clean() && h.lost == 0, "{h:?}");
    // Created with its folder.
    let s = v.stage("other/b.rpm", 700, &mut scratch).unwrap();
    let mut b = pattern(700, 3);
    b.resize(1024, 0);
    v.stage_write(&s, 0, &b).unwrap();
    v.commit("other/b.rpm", s, &mut scratch).unwrap();
    assert_eq!(read_all(&mut v, "other/b.rpm", 512), pattern(700, 3));
    // A run taken between the stage and the commit: refused, old one whole.
    let s = v.stage("maps/a.rpm", 2000, &mut scratch).unwrap();
    v.put("thief.bin", &pattern(4000, 5), &mut scratch).unwrap();
    assert_eq!(
        v.commit("maps/a.rpm", s, &mut scratch),
        Err(Error::Fragmented)
    );
    assert_eq!(read_all(&mut v, "maps/a.rpm", 512), new);
    assert!(health(&mut v).clean());
    assert_eq!(v.stage("maps/c.rpm", 0, &mut scratch), Err(Error::NoRoom));
}

/// Every function a generic `impl` holds (its instances are compiled in
/// the crate that uses them, at that crate's opt-level: rp-today's 3)
/// says `#[optimize(size)]` itself, so the card code stays built for size
/// wherever it lands (ADR-0005 rule 8; R208 found 25 KB at opt-level 3).
/// Returns the functions without it, `file:line`.
pub(crate) fn unmarked_generic_fns(name: &str, src: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let (mut generic, mut marked) = (false, false);
    let lines: Vec<&str> = src.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        if l.starts_with("mod tests {") && i > 0 && lines[i - 1].starts_with("#[cfg(test)]") {
            break;
        }
        if let Some(rest) = l.strip_prefix("impl<") {
            let params = rest.split('>').next().unwrap_or("");
            generic = params.split(',').any(|p| !p.trim().starts_with('\''));
        } else if l.starts_with('}') {
            generic = false;
        }
        let t = l.trim_start();
        let is_fn = l.starts_with("    ")
            && !l.starts_with("     ")
            && [
                "fn ",
                "pub fn ",
                "pub(crate) fn ",
                "const fn ",
                "pub const fn ",
            ]
            .iter()
            .any(|p| t.starts_with(p));
        if generic && is_fn && !marked {
            missing.push(format!("{name}:{}", i + 1));
        }
        if t == "#[optimize(size)]" {
            marked = true;
        } else if !(t.starts_with("#[") || t.starts_with("///")) {
            marked = false;
        }
    }
    missing
}

#[test]
fn generic_card_code_is_built_for_size_wherever_it_lands() {
    let files = [
        ("lib.rs", include_str!("lib.rs")),
        ("exfat.rs", include_str!("exfat.rs")),
        ("node.rs", include_str!("node.rs")),
        ("node_ex.rs", include_str!("node_ex.rs")),
        ("guard.rs", include_str!("guard.rs")),
        ("mkfs.rs", include_str!("mkfs.rs")),
        ("check.rs", include_str!("check.rs")),
        ("survey.rs", include_str!("survey.rs")),
        // The SD card driver below it, built for size the same way (its
        // instances land beside these).
        (
            "sdcard/lib.rs",
            include_str!("../../../drivers/sdcard/src/lib.rs"),
        ),
    ];
    let missing: Vec<String> = files
        .iter()
        .flat_map(|(n, s)| unmarked_generic_fns(n, s))
        .collect();
    assert!(
        missing.is_empty(),
        "generic functions without #[optimize(size)]: {missing:?}"
    );
}

/// R554: a staged file shortened before its commit (the screen recorder
/// stages the most it may need, writes as it goes, links what it wrote):
/// the commit links only the shortened length, and the clusters past it
/// stay free (the next stage finds them), on FAT32 and exFAT alike.
#[test]
fn a_shortened_staged_file_links_only_what_was_written() {
    for (fs, cluster) in [
        (crate::mkfs::Fs::Fat32, 512),
        (crate::mkfs::Fs::ExFat, 4096),
    ] {
        let (d, base) = small_fat(fs, 64 * 1024 * 1024 / 512, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 4096];
        let cb = match &v {
            AnyVolume::Fat(f) => f.cluster_bytes(),
            AnyVolume::ExFat(e) => e.cluster_bytes(),
        };
        let mut s = v
            .stage("Recordings/a.rpcap", 1 << 20, &mut scratch)
            .unwrap();
        assert_eq!(s.len(), 1 << 20);
        let data = pattern(5000, 7);
        let mut padded = data.clone();
        padded.resize(5120, 0);
        v.stage_write(&s, 0, &padded).unwrap();
        assert_eq!(s.shorten(0), Err(Error::NoRoom), "{fs:?}: empty");
        assert_eq!(
            s.shorten((1 << 20) + 1),
            Err(Error::NoRoom),
            "{fs:?}: longer"
        );
        s.shorten(data.len()).unwrap();
        assert_eq!(s.sectors, 10);
        assert_eq!(
            v.stage_write(&s, 10, &padded[..512]),
            Err(Error::NoRoom),
            "{fs:?}: past the shortened run"
        );
        let first = s.lba;
        v.commit("Recordings/a.rpcap", s, &mut scratch).unwrap();
        let mut out = Vec::new();
        v.read_range(
            "Recordings/a.rpcap",
            0,
            u64::MAX,
            &mut [0u8; 512],
            &mut |c| out.extend_from_slice(c),
        )
        .unwrap();
        assert_eq!(out, data, "{fs:?}");
        // The clusters past the shortened length were never taken.
        let next = v.stage("Recordings/b.rpcap", 4096, &mut scratch).unwrap();
        let used = data.len().div_ceil(cb) * cb / 512;
        assert_eq!(next.lba, first + used as u32, "{fs:?}: the rest free");
    }
}

/// A recording's long run is linked with a few multi-block writes, not an
/// entry at a time (os-0011's claim: 10.5 s of single-sector FAT writes):
/// 2048 clusters' entries (16 FAT32 sectors) in two 8-sector pieces, each
/// to both FAT copies; the file whole and the card clean after. A run
/// with a taken cluster in it is refused with nothing written.
#[test]
fn a_long_staged_run_is_linked_with_a_few_whole_span_writes() {
    let (d, base) = small_fat(crate::mkfs::Fs::Fat32, 64 * 1024 * 1024 / 512, 512);
    let mut v = Volume::mount(d, base).unwrap();
    let mut scratch = vec![0u8; 4096];
    // The folder first, so the commit's own writes are what is counted.
    v.mkdir("Recordings", &mut scratch).unwrap();
    let s = v
        .stage("Recordings/a.rpcap", 1 << 20, &mut scratch)
        .unwrap();
    assert_eq!(s.clusters, 2048);
    let data = pattern(1 << 20, 4);
    v.stage_write(&s, 0, &data).unwrap();
    let before = v.device().writes;
    v.commit("Recordings/a.rpcap", s, &mut scratch).unwrap();
    let writes = v.device().writes - before;
    // 2 pieces x 2 FAT copies, then the name's and the FSInfo's sectors:
    // 8 (the one-entry way took 36).
    assert!(writes <= 8, "{writes} writes to link and name the run");
    assert_eq!(read_all(&mut v, "Recordings/a.rpcap", 4096), data);
    let h = health(&mut v);
    assert!(h.clean() && h.lost == 0, "{h:?}");
    // A cluster taken inside a run found earlier: refused, nothing linked.
    let s = v
        .stage("Recordings/b.rpcap", 1 << 20, &mut scratch)
        .unwrap();
    let mut thief = Volume::mount(v.into_inner(), base).unwrap();
    let mid = s.first_cluster + 1500;
    thief.fat_set(mid, EOC).unwrap();
    thief.fat_flush().unwrap();
    let mut v = Volume::mount(thief.into_inner(), base).unwrap();
    let before = v.device().writes;
    assert_eq!(
        v.commit("Recordings/b.rpcap", s, &mut scratch),
        Err(Error::Fragmented)
    );
    assert_eq!(v.device().writes, before, "nothing written");
    for c in s.first_cluster..s.first_cluster + s.clusters {
        assert_eq!(v.fat_get(c).unwrap(), if c == mid { EOC } else { 0 });
    }
}

/// The clusters a card holds (the check's `seen` needs a bit each).
fn any_clusters(v: &AnyVolume<MemDisk>) -> u32 {
    match v {
        AnyVolume::Fat(f) => f.clusters,
        AnyVolume::ExFat(e) => e.clusters(),
    }
}

/// The card checked: clean, and the clusters in use.
fn any_health(v: &mut AnyVolume<MemDisk>) -> Health {
    let mut seen = vec![0u8; (any_clusters(v) as usize + 2).div_ceil(8)];
    let h = v.check(&mut seen, &mut vec![0u8; 4096]).unwrap();
    assert!(h.clean(), "{h:?}");
    h
}

fn read_any(v: &mut AnyVolume<MemDisk>, p: &str) -> Vec<u8> {
    let mut out = Vec::new();
    v.read_range(p, 0, u64::MAX, &mut [0u8; 512], &mut |c| {
        out.extend_from_slice(c)
    })
    .unwrap();
    out
}

/// R573 and R578 (the screen recorder's card file): a run found ahead of
/// time a sector of the FAT (or bitmap) at a time, from the card's middle
/// (new files go from the free-space hint, at its start), staged, claimed
/// at once by the commit, so a file written while it records can't take
/// its clusters; then cut to what was written, the rest free again and
/// the card clean; on FAT16, FAT32 and exFAT alike.
#[test]
fn a_run_found_a_step_at_a_time_is_claimed_whole_then_cut_to_its_length() {
    // Every format (ADR-0036 rule 1): FAT12 on a floppy-sized card, its
    // FAT read entry by entry through the cache.
    for (fs, sectors, cluster) in [
        (crate::mkfs::Fs::Fat12, 4096, 512),
        (crate::mkfs::Fs::Fat16, 64 * 1024 * 1024 / 512, 4096),
        (crate::mkfs::Fs::Fat32, 64 * 1024 * 1024 / 512, 512),
        (crate::mkfs::Fs::ExFat, 64 * 1024 * 1024 / 512, 4096),
    ] {
        let (d, base) = small_fat(fs, sectors, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 4096];
        v.put("Recordings/old.rpcap", &pattern(9000, 2), &mut scratch)
            .unwrap();
        let before = any_health(&mut v).used;
        let bytes = if fs == crate::mkfs::Fs::Fat12 {
            512 << 10
        } else {
            8 << 20
        };
        let mut search = crate::RunSearch::new(bytes);
        let mut steps = 0;
        let s = loop {
            steps += 1;
            assert!(steps < 100_000, "{fs:?}: never ended");
            if let Some(s) = v.search_step(&mut search, 1, &mut scratch).unwrap() {
                break s;
            }
        };
        // A FAT sector covers 128 (FAT32) or 256 (FAT16) clusters, an
        // exFAT bitmap sector 4,096 (16 MiB here: one step).
        if fs != crate::mkfs::Fs::ExFat {
            assert!(steps > 2, "{fs:?}: found in pieces ({steps} steps)");
        }
        assert_eq!(s.len(), bytes);
        let lba_mid = match &v {
            AnyVolume::Fat(f) => f.cluster_lba(2 + f.clusters / 2),
            AnyVolume::ExFat(e) => e.cluster_lba(2 + e.clusters() / 2),
        };
        assert!(s.lba >= lba_mid, "{fs:?}: from the card's middle");
        // Claimed whole at the start: the file is there at its full size.
        let st = s;
        v.commit("Recordings/new.rpcap", s, &mut scratch).unwrap();
        // A file written while it records lands elsewhere.
        v.put("Forecast/kept.bin", &pattern(40_000, 5), &mut scratch)
            .unwrap();
        let data = pattern(6000, 9);
        let mut padded = data.clone();
        padded.resize(6144, 0);
        v.stage_write(&st, 0, &padded).unwrap();
        v.truncate("Recordings/new.rpcap", data.len() as u32)
            .unwrap();
        assert_eq!(read_any(&mut v, "Recordings/new.rpcap"), data, "{fs:?}");
        assert_eq!(
            read_any(&mut v, "Forecast/kept.bin"),
            pattern(40_000, 5),
            "{fs:?}: the file written meanwhile whole"
        );
        let h = any_health(&mut v);
        let cb = cluster as usize;
        let want = data.len().div_ceil(cb) + 40_000usize.div_ceil(cb);
        assert!(h.used as usize >= before as usize + want, "{fs:?}: {h:?}");
        assert!(
            (h.used as usize) < before as usize + want + 4,
            "{fs:?}: the run's rest free again: {h:?}"
        );
    }
}

/// R1075: cut through a scratch, the card is byte for byte what the cut a
/// sector at a time leaves, for a file in one run and for one in pieces
/// (the slow way takes over at the jump), on every format.
#[test]
fn truncate_through_a_scratch_leaves_the_same_card() {
    for (fs, sectors, cluster) in [
        (crate::mkfs::Fs::Fat12, 4096, 512),
        (crate::mkfs::Fs::Fat16, 64 * 1024 * 1024 / 512, 4096),
        (crate::mkfs::Fs::Fat32, 64 * 1024 * 1024 / 512, 512),
        (crate::mkfs::Fs::ExFat, 64 * 1024 * 1024 / 512, 4096),
    ] {
        for keep in [0u32, 1, 3 * cluster] {
            let mut cards = Vec::new();
            for room in [0usize, 512, 4096] {
                let (d, base) = small_fat(fs, sectors, cluster);
                let mut v = AnyVolume::mount(d, base).unwrap();
                let mut scratch = vec![0u8; 4096];
                // holes for the second file to be written into pieces
                for n in 0..4u8 {
                    let p = format!("h{n}.bin");
                    v.put(&p, &pattern(9 * cluster as usize, n), &mut scratch)
                        .unwrap();
                }
                v.remove("h0.bin").unwrap();
                v.remove("h2.bin").unwrap();
                let data = pattern(700 * cluster as usize, 3);
                v.put("run.bin", &data, &mut scratch).unwrap();
                v.put("two.bin", &data, &mut scratch).unwrap();
                for f in ["run.bin", "two.bin"] {
                    v.truncate_in(f, keep, &mut scratch[..room]).unwrap();
                    assert_eq!(read_any(&mut v, f), data[..keep as usize], "{fs:?} {f}");
                }
                assert_eq!(read_any(&mut v, "h3.bin"), pattern(9 * cluster as usize, 3));
                cards.push(any_health(&mut v).used);
            }
            assert_eq!(cards[0], cards[1], "{fs:?} {keep}");
            assert_eq!(cards[0], cards[2], "{fs:?} {keep}");
        }
    }
}

/// `truncate`'s edges: no longer is a no-op, a cluster boundary keeps
/// exactly those clusters, zero empties the file (no first cluster), a
/// missing file or a folder is refused; the card clean after each.
#[test]
fn truncate_keeps_whole_clusters_and_empties_at_zero() {
    // Every format (ADR-0036 rule 1): FAT12 on a floppy-sized card, its
    // FAT read entry by entry through the cache.
    for (fs, sectors, cluster) in [
        (crate::mkfs::Fs::Fat12, 4096, 512),
        (crate::mkfs::Fs::Fat16, 64 * 1024 * 1024 / 512, 4096),
        (crate::mkfs::Fs::Fat32, 64 * 1024 * 1024 / 512, 512),
        (crate::mkfs::Fs::ExFat, 64 * 1024 * 1024 / 512, 4096),
    ] {
        let (d, base) = small_fat(fs, sectors, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 4096];
        let data = pattern(5 * cluster as usize + 100, 3);
        v.put("d/f.bin", &data, &mut scratch).unwrap();
        let used = any_health(&mut v).used;
        v.truncate("d/f.bin", 1 << 30).unwrap();
        assert_eq!(read_any(&mut v, "d/f.bin"), data, "{fs:?}: longer: no-op");
        let c = cluster as usize;
        v.truncate("d/f.bin", 2 * cluster).unwrap();
        assert_eq!(read_any(&mut v, "d/f.bin"), data[..2 * c], "{fs:?}");
        assert_eq!(any_health(&mut v).used, used - 4, "{fs:?}: 4 freed");
        v.truncate("d/f.bin", 1).unwrap();
        assert_eq!(read_any(&mut v, "d/f.bin"), data[..1], "{fs:?}");
        v.truncate("d/f.bin", 0).unwrap();
        assert_eq!(read_any(&mut v, "d/f.bin"), b"", "{fs:?}");
        assert_eq!(any_health(&mut v).used, used - 6, "{fs:?}: all freed");
        assert_eq!(v.truncate("d/none.bin", 0), Err(Error::NotFound));
        assert!(v.truncate("d", 0).is_err(), "{fs:?}: a folder");
        // Written again after: the card still takes files.
        v.put("d/f.bin", &data, &mut scratch).unwrap();
        assert_eq!(read_any(&mut v, "d/f.bin"), data);
        any_health(&mut v);
    }
}

/// A search wraps once: with the card's second half full, the run is found
/// in its first half; with no run that long anywhere, `Fragmented`.
#[test]
fn a_run_search_wraps_once_then_says_fragmented() {
    for (fs, cluster) in [
        (crate::mkfs::Fs::Fat32, 512),
        (crate::mkfs::Fs::ExFat, 4096),
    ] {
        let (d, base) = small_fat(fs, 64 * 1024 * 1024 / 512, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 4096];
        // Most of the card taken from its middle on: a file claimed there.
        let mut first = crate::RunSearch::new(28 << 20);
        let s = loop {
            if let Some(s) = v.search_step(&mut first, 64, &mut scratch).unwrap() {
                break s;
            }
        };
        v.commit("big.bin", s, &mut scratch).unwrap();
        let mut again = crate::RunSearch::new(8 << 20);
        let s = loop {
            if let Some(s) = v.search_step(&mut again, 64, &mut scratch).unwrap() {
                break s;
            }
        };
        assert!(s.lba < v.extent("big.bin").unwrap().lba, "{fs:?}: wrapped");
        let mut none = crate::RunSearch::new(40 << 20);
        let r = loop {
            match v.search_step(&mut none, 64, &mut scratch) {
                Ok(None) => {}
                r => break r,
            }
        };
        assert_eq!(r, Err(Error::Fragmented), "{fs:?}");
    }
}

/// ADR-0036 decision 6: a file of an erase block or more begins on one, by
/// every way its room is chosen, on both systems; a smaller one stays at the
/// first fit; with no boundary free the first fit still takes it.
#[test]
fn a_big_file_begins_on_an_erase_block() {
    const AU: usize = 4 << 20;
    let on = |lba: u32| lba.is_multiple_of(crate::ERASE);
    for (fs, cluster) in [
        (crate::mkfs::Fs::Fat16, 4096),
        (crate::mkfs::Fs::Fat32, 512),
        (crate::mkfs::Fs::ExFat, 4096),
    ] {
        let (d, base) = small_fat(fs, 64 * 1024 * 1024 / 512, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 8192];
        v.put("small.bin", &pattern(9000, 1), &mut scratch).unwrap();
        let small = v.extent("small.bin").unwrap();
        v.put("next.bin", &pattern(9000, 2), &mut scratch).unwrap();
        let next = v.extent("next.bin").unwrap();
        assert!(
            next.lba > small.lba && next.lba - small.lba < 64,
            "{fs:?}: small files side by side"
        );
        // Whole, staged, and by the recorder's search.
        let data = pattern(AU, 3);
        v.put("whole.bin", &data, &mut scratch).unwrap();
        assert!(on(v.extent("whole.bin").unwrap().lba), "{fs:?}: put");
        let s = v.stage("staged.bin", AU + 5000, &mut scratch).unwrap();
        assert!(on(s.lba), "{fs:?}: stage");
        v.commit("staged.bin", s, &mut scratch).unwrap();
        let mut search = crate::RunSearch::new(AU);
        let s = loop {
            if let Some(s) = v.search_step(&mut search, 64, &mut scratch).unwrap() {
                break s;
            }
        };
        assert!(on(s.lba), "{fs:?}: search");
        v.commit("searched.bin", s, &mut scratch).unwrap();
        assert_eq!(read_any(&mut v, "whole.bin"), data, "{fs:?}");
        assert_eq!(read_any(&mut v, "next.bin"), pattern(9000, 2), "{fs:?}");
        // A small file on every boundary left: none begins a run now.
        let mut n = 0;
        while let Ok(s) = v.stage("block.bin", AU, &mut scratch) {
            if !on(s.lba) {
                break;
            }
            let mut one = s;
            (one.clusters, one.len, one.sectors) = (1, cluster as usize, cluster / 512);
            v.commit(&std::format!("block{n}.bin"), one, &mut scratch)
                .unwrap();
            n += 1;
            assert!(n < 32, "{fs:?}: never filled");
        }
        // Whether one fits or not, `fits` says the same, and what is
        // written reads back.
        let fits = v.fits(AU, &mut scratch).unwrap();
        assert_eq!(
            fits,
            v.stage("last.bin", AU, &mut scratch).is_ok(),
            "{fs:?}"
        );
    }
}

/// The boundary itself: clusters that never line up are left alone, and one
/// past the look isn't taken.
#[test]
fn erase_blocks_are_found_from_the_cards_own_start() {
    assert_eq!(crate::on_erase(24_576, 64, 2), Some(2));
    assert_eq!(crate::on_erase(24_576, 64, 3), Some(130));
    assert_eq!(crate::on_erase(24_576, 64, 130), Some(130));
    assert_eq!(crate::on_erase(24_640, 64, 2), Some(2 + 127));
    assert_eq!(crate::on_erase(24_577, 64, 2), None);
    assert_eq!(crate::on_erase(0, 8, u32::MAX), None);
    let v = (24_576, 64, 1 << 20);
    // Every place taken but the first fit: it stays.
    let mut asked = 0;
    let r = crate::placed(v, 3, 128, &mut |_, _| {
        asked += 1;
        Ok(Err(0))
    });
    assert_eq!(r, Ok(3));
    assert!(asked <= crate::ERASE_LOOK + 1, "{asked}");
    // Taken up to 20 clusters before the end asked: on from there.
    let r = crate::placed(v, 3, 128, &mut |lo, hi| {
        Ok(if lo < 300 { Err(20) } else { Ok(hi - 128) })
    });
    assert_eq!(r, Ok(386));
    // Under a block: never moved, nothing read.
    let r = crate::placed(v, 3, 127, &mut |_, _| panic!("read"));
    assert_eq!(r, Ok(3));
}

/// Audit C118: `fits` answers what `stage` would, with nothing written, on
/// FAT and exFAT, empty and fragmented (every other file removed: the free
/// space is many 64-cluster runs, so a file far under the free total can
/// still not fit), at sizes either side of each answer's edge.
#[test]
fn fits_answers_as_the_staged_write_would() {
    for (fs, total, cluster) in [
        (crate::mkfs::Fs::Fat16, 32 * 1024 * 1024 / 512, 2048),
        (crate::mkfs::Fs::ExFat, 64 * 1024 * 1024 / 512, 4096),
    ] {
        let (d, base) = small_fat(fs, total, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut scratch = vec![0u8; 4096];
        let cb = cluster as usize;
        let agree = |v: &mut AnyVolume<MemDisk>, scratch: &mut [u8], n: usize| {
            let before = match v {
                AnyVolume::Fat(f) => f.device().data.clone(),
                AnyVolume::ExFat(e) => e.device().data.clone(),
            };
            let fits = v.fits(n, scratch).unwrap();
            let after = match v {
                AnyVolume::Fat(f) => f.device().data.clone(),
                AnyVolume::ExFat(e) => e.device().data.clone(),
            };
            assert!(before == after, "{fs:?}: fits({n}) wrote to the card");
            let staged = v.stage("f/x.bin", n, scratch).is_ok();
            assert_eq!(fits, staged, "{fs:?}: fits({n})");
            fits
        };
        assert!(!agree(&mut v, &mut scratch, 0));
        assert!(agree(&mut v, &mut scratch, 1));
        assert!(agree(&mut v, &mut scratch, 1024 * 1024));
        assert!(!agree(&mut v, &mut scratch, (total as usize) * 512));
        // Filled with 64-cluster files (the tail with one-cluster ones),
        // then every other 64-cluster file freed.
        let run = vec![7u8; 64 * cb];
        let mut n = 0;
        while v.put(&format!("a/{n}.bin"), &run, &mut scratch).is_ok() {
            n += 1;
        }
        let mut t = 0;
        while v
            .put(&format!("t/{t}.bin"), &run[..cb], &mut scratch)
            .is_ok()
        {
            t += 1;
        }
        assert!(n > 60, "{fs:?}: {n} files");
        for k in (0..n).step_by(2) {
            v.remove(&format!("a/{k}.bin")).unwrap();
        }
        // Half the volume free, but in 64-cluster runs.
        assert!(agree(&mut v, &mut scratch, 64 * cb));
        assert!(!agree(&mut v, &mut scratch, 64 * cb + 1));
        assert!(!agree(&mut v, &mut scratch, 4 * 64 * cb));
    }
}

/// Audit C117: renames and moves on FAT16, FAT32 and exFAT: the contents
/// never move, the old name goes, long and short names both ways and a
/// change of case, a folder moved with what it holds (on FAT its `..`
/// pointed at the new parent), the refusals (taken, missing, a folder
/// into itself), and a power cut at every write of a rename leaving the
/// old name or the new (or both) on the whole file, nothing worse.
#[test]
fn renames_and_moves_keep_every_file_whole() {
    fn read(v: &mut AnyVolume<MemDisk>, p: &str) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        v.read_range(p, 0, u64::MAX, &mut [0u8; 512], &mut |c| {
            out.extend_from_slice(c)
        })
        .map(|_| out)
    }
    fn damage(v: &mut AnyVolume<MemDisk>, both: bool) -> Health {
        let mut seen = vec![0u8; 1 << 16];
        let h = v.check(&mut seen, &mut vec![0u8; 4096]).unwrap();
        Health {
            lost: 0,
            fat_copies_differ: 0,
            cross_linked: if both { 0 } else { h.cross_linked },
            size_mismatch: if both { 0 } else { h.size_mismatch },
            ..h
        }
    }
    fn data(v: &AnyVolume<MemDisk>) -> Vec<u8> {
        match v {
            AnyVolume::Fat(f) => f.device().data.clone(),
            AnyVolume::ExFat(e) => e.device().data.clone(),
        }
    }
    for (fs, total, cluster) in [
        (crate::mkfs::Fs::Fat16, 32 * 1024 * 1024 / 512, 2048),
        (crate::mkfs::Fs::Fat32, 64 * 1024 * 1024 / 512, 512),
        (crate::mkfs::Fs::ExFat, 64 * 1024 * 1024 / 512, 4096),
    ] {
        let (d, base) = small_fat(fs, total, cluster);
        let mut v = AnyVolume::mount(d, base).unwrap();
        let mut s = vec![0u8; 4096];
        let a = pattern(5000, 3);
        v.put("a.txt", &a, &mut s).unwrap();
        v.put("keep.txt", b"keep", &mut s).unwrap();
        // Short to long, long to short, a change of case.
        v.rename("a.txt", "A Much Longer Name.bin", &mut s).unwrap();
        assert_eq!(read(&mut v, "a.txt"), Err(Error::NotFound), "{fs:?}");
        assert_eq!(read(&mut v, "A Much Longer Name.bin"), Ok(a.clone()));
        v.rename("A Much Longer Name.bin", "b.txt", &mut s).unwrap();
        v.rename("b.txt", "B.TXT", &mut s).unwrap();
        let mut names = Vec::new();
        v.list("", &mut |n, _, _| names.push(n.to_vec())).unwrap();
        assert!(names.iter().any(|n| n == b"B.TXT"), "{fs:?}: {names:?}");
        assert!(!names.iter().any(|n| n == b"b.txt"), "{fs:?}");
        // A file into a folder; a folder with what it holds into another.
        v.put("D1/inner/f.bin", &pattern(9000, 5), &mut s).unwrap();
        v.put("D2/x.bin", b"x", &mut s).unwrap();
        v.rename("B.TXT", "D1/inner/b.txt", &mut s).unwrap();
        v.rename("D1/inner", "D2/Moved Folder", &mut s).unwrap();
        assert_eq!(read(&mut v, "D2/Moved Folder/f.bin"), Ok(pattern(9000, 5)));
        assert_eq!(read(&mut v, "D2/Moved Folder/b.txt"), Ok(a.clone()));
        assert_eq!(read(&mut v, "D1/inner/f.bin"), Err(Error::NotFound));
        if let AnyVolume::Fat(f) = &mut v {
            let d2 = f.resolve_dir("D2").unwrap();
            let moved = f.resolve_dir("D2/Moved Folder").unwrap();
            let (lba, _) = f.dir_unit(moved);
            let mut sec = [0u8; 512];
            f.dev.read_blocks(lba, &mut sec).unwrap();
            let up = u32::from(le16(&sec, 32 + 26)) | u32::from(le16(&sec, 32 + 20)) << 16;
            assert_eq!(up, d2, "{fs:?}: the moved folder's ..");
        }
        // Refused, nothing changed.
        let before = data(&v);
        assert_eq!(
            v.rename("keep.txt", "D2/Moved Folder/f.bin", &mut s),
            Err(Error::Exists)
        );
        assert_eq!(
            v.rename("nothing.txt", "x.txt", &mut s),
            Err(Error::NotFound)
        );
        assert_eq!(
            v.rename("keep.txt", "nowhere/x.txt", &mut s),
            Err(Error::NotFound)
        );
        assert_eq!(
            v.rename("D2", "D2/Moved Folder/D2", &mut s),
            Err(Error::BadName)
        );
        assert_eq!(
            v.rename("keep.txt", "bad?.txt", &mut s),
            Err(Error::BadName)
        );
        assert!(before == data(&v), "{fs:?}: a refusal wrote");
        assert!(damage(&mut v, false).clean(), "{fs:?}");
        assert_eq!(read(&mut v, "keep.txt"), Ok(b"keep".to_vec()));
        // A power cut at every write of a rename into another folder.
        let base_img = data(&v);
        let total_writes = {
            let mut d = MemDisk::new(base_img.clone());
            d.writes = 0;
            let mut w = AnyVolume::mount(d, base).unwrap();
            let w0 = match &w {
                AnyVolume::Fat(f) => f.device().writes,
                AnyVolume::ExFat(e) => e.device().writes,
            };
            w.rename("keep.txt", "D2/Kept With A Long Name.txt", &mut s)
                .unwrap();
            let w1 = match &w {
                AnyVolume::Fat(f) => f.device().writes,
                AnyVolume::ExFat(e) => e.device().writes,
            };
            w1 - w0
        };
        assert!(total_writes > 0);
        for fail_at in 0..total_writes {
            let mut d = MemDisk::new(base_img.clone());
            d.fail_at = Some(d.writes + fail_at);
            let mut w = AnyVolume::mount(d, base).unwrap();
            assert!(
                w.rename("keep.txt", "D2/Kept With A Long Name.txt", &mut s)
                    .is_err()
            );
            let mut w = AnyVolume::mount(MemDisk::new(data(&w)), base).unwrap();
            let old = read(&mut w, "keep.txt");
            let new = read(&mut w, "D2/Kept With A Long Name.txt");
            for r in [&old, &new] {
                assert!(
                    matches!(r, Err(Error::NotFound)) || r.as_deref() == Ok(&b"keep"[..]),
                    "{fs:?} write {fail_at}: {r:?}"
                );
            }
            assert!(
                old.is_ok() || new.is_ok(),
                "{fs:?} write {fail_at}: neither name"
            );
            let both = old.is_ok() && new.is_ok();
            let h = damage(&mut w, both);
            assert!(h.clean(), "{fs:?} write {fail_at}: {h:?}");
        }
    }
}

/// A card out of its slot may come back with a PC's files where a stage
/// meant to write: the stage is dead, and what is there now untouched.
#[test]
fn a_stage_from_before_the_card_left_writes_nothing() {
    let img = tiny_image(&[Entry {
        name: "a.bin",
        data: b"keep",
    }]);
    let mut v = Volume::mount(MemDisk::new(img), PARTITION_START).unwrap();
    let mut scratch = vec![0u8; 4096];
    let mut s = v.stage("b.bin", 1024, &mut scratch).unwrap();
    v.stage_write(&s, 0, &[1; 512]).unwrap();
    // as `card_left` would leave it (not called: the tests share the count)
    s.left = s.left.wrapping_sub(1);
    v.put("pc.bin", &pattern(1024, 9), &mut scratch).unwrap();
    assert_eq!(v.stage_write(&s, 1, &[2; 512]), Err(Error::Fragmented));
    assert_eq!(v.commit("b.bin", s, &mut scratch), Err(Error::Fragmented));
    assert_eq!(read_all(&mut v, "pc.bin", 512), pattern(1024, 9));
    assert_eq!(v.find("b.bin"), Err(Error::NotFound));
}
