use super::*;

/// A game's memory: `pages` (virtual page, physical page, writable) and
/// one device window (virtual base, physical base, 4 KiB).
struct World {
    pages: Vec<(u32, u32, bool)>,
    window: Option<(u32, u32)>,
}

impl GameMemory for World {
    fn phys(&mut self, va: u32, write: bool) -> Option<u32> {
        let (_, pa, w) = self.pages.iter().find(|p| p.0 == va & !0xFFF)?;
        (!write || *w).then_some(pa + (va & 0xFFF))
    }
    fn device(&mut self, va: u32) -> Option<(u32, u32)> {
        let (vb, pb) = self.window?;
        (va >= vb && va - vb < 4096).then(|| (pb + (va - vb), 4096 - (va - vb)))
    }
}

/// Four pages at 0x7800_0000: the first two contiguous, the third
/// elsewhere, the fourth read-only; a window at 0x0060_1000 for the
/// device at 0x4110_0000.
fn world() -> World {
    World {
        pages: vec![
            (0x7800_0000, 0xA200_0000, true),
            (0x7800_1000, 0xA200_1000, true),
            (0x7800_2000, 0xA300_0000, true),
            (0x7800_3000, 0xA300_1000, false),
        ],
        window: Some((0x0060_1000, 0x4110_0000)),
    }
}

const MEM: u32 = dcmd::INC_SRC | dcmd::INC_TRG;
const OUT: u32 = 0xA800_0100;

fn go(w: &World, chain: &[Desc]) -> Result<Vec<HwDesc>, DmaError> {
    let mut w = World {
        pages: w.pages.clone(),
        window: w.window,
    };
    let mut out = [[0xDEAD; 4]; MAX_OUT];
    let n = translate(&mut w, chain, &mut out, OUT)?;
    Ok(out[..n].to_vec())
}

#[test]
fn a_contiguous_copy_is_one_descriptor_with_physical_addresses() {
    let w = world();
    let got = go(
        &w,
        &[Desc {
            src: 0x7800_0100,
            dst: 0x7800_1100,
            cmd: MEM | 0x400,
        }],
    )
    .unwrap();
    assert_eq!(got, [[STOP, 0xA200_0100, 0xA200_1100, MEM | 0x400]]);
}

#[test]
fn a_descriptor_splits_where_its_pages_are_not_contiguous() {
    let w = world();
    // 0x7800_1F00..0x7800_2100 crosses into the page placed elsewhere.
    let got = go(
        &w,
        &[Desc {
            src: 0x7800_1F00,
            dst: 0x7800_0000,
            cmd: MEM | 0x200,
        }],
    )
    .unwrap();
    assert_eq!(
        got,
        [
            [OUT + 16, 0xA200_1F00, 0xA200_0000, MEM | 0x100],
            [STOP, 0xA300_0000, 0xA200_0100, MEM | 0x100],
        ]
    );
}

#[test]
fn both_sides_split_at_their_own_edges() {
    let w = world();
    // The source crosses 0x7800_2000 after 0x80 bytes; the target crosses
    // 0x7800_2000 after 0x100: three pieces.
    let got = go(
        &w,
        &[Desc {
            src: 0x7800_1F80,
            dst: 0x7800_1F00,
            cmd: MEM | 0x200,
        }],
    )
    .unwrap();
    let lens: Vec<u32> = got.iter().map(|d| d[3] & dcmd::LEN).collect();
    assert_eq!(lens, [0x80, 0x80, 0x100]);
    assert_eq!(got[1][1], 0xA300_0000);
    assert_eq!(got[2][2], 0xA300_0000);
    assert_eq!(lens.iter().sum::<u32>(), 0x200);
}

#[test]
fn a_chain_is_linked_in_order_and_ends_with_stop() {
    let w = world();
    let d = Desc {
        src: 0x7800_0000,
        dst: 0x7800_1000,
        cmd: MEM | 0x40,
    };
    let got = go(&w, &[d, d, d]).unwrap();
    let links: Vec<u32> = got.iter().map(|d| d[0]).collect();
    assert_eq!(links, [OUT + 16, OUT + 32, STOP]);
}

#[test]
fn memory_not_the_games_or_read_only_is_refused() {
    let w = world();
    // The kernel's own memory, named by its physical address.
    let kernel = Desc {
        src: 0x7800_0000,
        dst: 0xA800_8000,
        cmd: MEM | 0x40,
    };
    assert_eq!(go(&w, &[kernel]), Err(DmaError::NotYours(0)));
    // Running off the end of the game's pages.
    let off_end = Desc {
        src: 0x7800_0000,
        dst: 0x7800_2F00,
        cmd: MEM | 0x200,
    };
    assert_eq!(go(&w, &[off_end]), Err(DmaError::NotYours(0)));
    // A target in the read-only page; a source there is fine.
    let ro = Desc {
        src: 0x7800_0000,
        dst: 0x7800_3000,
        cmd: MEM | 0x40,
    };
    assert_eq!(go(&w, &[ro]), Err(DmaError::NotYours(0)));
    let from_ro = Desc {
        src: 0x7800_3000,
        dst: 0x7800_0000,
        cmd: MEM | 0x40,
    };
    assert!(go(&w, &[from_ro]).is_ok());
    // An address past the top wraps nowhere.
    let wrap = Desc {
        src: 0xFFFF_FFF0,
        dst: 0x7800_0000,
        cmd: MEM | 0x40,
    };
    assert_eq!(go(&w, &[wrap]), Err(DmaError::NotYours(0)));
}

#[test]
fn a_refusal_anywhere_writes_nothing() {
    let good = Desc {
        src: 0x7800_0000,
        dst: 0x7800_1000,
        cmd: MEM | 0x40,
    };
    let bad = Desc {
        dst: 0xA800_8000,
        ..good
    };
    let mut out = [[0xDEAD; 4]; MAX_OUT];
    assert_eq!(
        translate(&mut world(), &[good, good, bad], &mut out, OUT),
        Err(DmaError::NotYours(2))
    );
    assert!(out.iter().all(|d| *d == [0xDEAD; 4]));
}

#[test]
fn a_device_side_must_be_a_granted_window() {
    let w = world();
    // Memory into the device's FIFO: the target holds still.
    let to_fifo = Desc {
        src: 0x7800_0000,
        dst: 0x0060_1040,
        cmd: dcmd::INC_SRC | dcmd::FLOW_TRG | 0x1000,
    };
    assert_eq!(
        go(&w, &[to_fifo]).unwrap(),
        [[
            STOP,
            0xA200_0000,
            0x4110_0040,
            dcmd::INC_SRC | dcmd::FLOW_TRG | 0x1000
        ]]
    );
    // A FIFO address outside the window, or a window not granted.
    let elsewhere = Desc {
        dst: 0x4110_0040,
        ..to_fifo
    };
    assert_eq!(go(&w, &[elsewhere]), Err(DmaError::NoGrant(0)));
    let none = World {
        window: None,
        ..world()
    };
    assert_eq!(go(&none, &[to_fifo]), Err(DmaError::NoGrant(0)));
    // The window's last bytes hold no whole word.
    let edge = Desc {
        dst: 0x0060_1FFE,
        ..to_fifo
    };
    assert_eq!(go(&w, &[edge]), Err(DmaError::NoGrant(0)));
    // From the device into memory, split at the memory side's edge only.
    let from_fifo = Desc {
        src: 0x0060_1040,
        dst: 0x7800_1F00,
        cmd: dcmd::INC_TRG | dcmd::FLOW_SRC | 0x200,
    };
    let got = go(&w, &[from_fifo]).unwrap();
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|d| d[1] == 0x4110_0040));
}

#[test]
fn refused_flags_lengths_and_counts() {
    let w = world();
    let d = Desc {
        src: 0x7800_0000,
        dst: 0x7800_1000,
        cmd: MEM | 0x40,
    };
    for bad in [
        dcmd::END_IRQ,
        dcmd::START_IRQ,
        dcmd::FLY_BY_S,
        dcmd::FLY_BY_T,
        dcmd::CMP_EN,
        dcmd::ADDR_MODE,
    ] {
        let x = Desc {
            cmd: d.cmd | bad,
            ..d
        };
        assert_eq!(go(&w, &[d, x]), Err(DmaError::Flags(1)), "{bad:#x}");
    }
    let empty = Desc { cmd: MEM, ..d };
    assert_eq!(go(&w, &[empty]), Err(DmaError::Flags(0)));
    let still = Desc { cmd: 0x40, ..d };
    assert_eq!(go(&w, &[still]), Err(DmaError::Flags(0)));
    assert_eq!(go(&w, &[]), Err(DmaError::Count));
    assert_eq!(go(&w, &[d; MAX_IN + 1]), Err(DmaError::Count));
    assert_eq!(go(&w, &[d; MAX_IN]).map(|c| c.len()), Ok(MAX_IN));
}

#[test]
fn a_chain_that_splits_past_the_kernels_room_is_refused() {
    // Every page apart: each 0x1100-byte copy from page offset 0xF80
    // splits three ways on its source.
    let w = World {
        pages: (0..8u32)
            .map(|k| (0x7800_0000 + k * 0x1000, 0xA200_0000 + k * 0x2000, true))
            .collect(),
        window: None,
    };
    let d = Desc {
        src: 0x7800_0F80,
        dst: 0x7800_4000,
        cmd: MEM | 0x1100,
    };
    let three = go(&w, &[d]).unwrap();
    assert_eq!(three.len(), 4, "the target splits too: {three:x?}");
    let fits = MAX_OUT / 4;
    assert!(go(&w, &vec![d; fits]).is_ok());
    assert_eq!(go(&w, &vec![d; fits + 1]), Err(DmaError::TooLong));
}

#[test]
fn cache_calls_cover_only_the_games_memory() {
    let mut w = world();
    assert!(check_range(&mut w, CacheOp::Clean, 0x7800_0F00, 0x200));
    assert!(check_range(&mut w, CacheOp::Clean, 0x7800_3000, 0x40));
    assert!(!check_range(&mut w, CacheOp::Invalidate, 0x7800_3000, 0x40));
    assert!(!check_range(
        &mut w,
        CacheOp::CleanInvalidate,
        0x7800_2F00,
        0x200
    ));
    assert!(!check_range(&mut w, CacheOp::Clean, 0x7800_3F00, 0x200));
    assert!(!check_range(&mut w, CacheOp::Clean, 0xA800_8000, 0x40));
    assert!(!check_range(&mut w, CacheOp::Clean, 0x7800_0000, 0));
    assert!(!check_range(&mut w, CacheOp::Clean, 0xFFFF_FFC0, 0x80));
    // Past the most one call covers, though every page is the game's.
    let mut big = World {
        pages: (0..32u32)
            .map(|k| (0x7800_0000 + k * 0x1000, 0xA200_0000 + k * 0x1000, true))
            .collect(),
        window: None,
    };
    assert!(check_range(
        &mut big,
        CacheOp::Clean,
        0x7800_0000,
        CACHE_MOST
    ));
    assert!(!check_range(
        &mut big,
        CacheOp::Clean,
        0x7800_0000,
        CACHE_MOST + 1
    ));
    assert!(check_range(&mut w, CacheOp::Drain, 0, 0));
    assert_eq!(CacheOp::from_u32(3), Some(CacheOp::Drain));
    assert_eq!(CacheOp::from_u32(4), None);
}

#[test]
fn the_chain_sits_on_the_controllers_16_byte_boundary() {
    // `Dma::arm_chain` refuses a chain whose address has any of the low
    // four bits set (`DDADR`'s flags): the type carries the alignment.
    assert_eq!(core::mem::align_of::<Chain>(), 16);
    let chains = [Chain::new(), Chain::new()];
    for c in &chains {
        assert_eq!(c.0.as_ptr() as usize % 16, 0);
    }
}

/// A frame's chain in the bulk form: `count` descriptors read through a
/// closure, as the kernel reads them from the game's memory.
fn bulk(w: &World, chain: &[Desc], room: usize) -> Result<Vec<HwDesc>, DmaError> {
    let mut w = World {
        pages: w.pages.clone(),
        window: w.window,
    };
    let mut out = vec![[0xDEAD; 4]; room];
    let n = translate_bulk(
        &mut w,
        chain.len(),
        &mut |k| chain.get(k).copied(),
        &mut out,
        OUT,
    )?;
    Ok(out[..n].to_vec())
}

#[test]
fn the_bulk_form_agrees_with_the_checked_one_on_every_chain_it_takes() {
    let w = world();
    let chains: [&[Desc]; 3] = [
        &[Desc {
            src: 0x7800_0100,
            dst: 0x7800_1100,
            cmd: MEM | 0x400,
        }],
        // Splitting at the non-contiguous third page, both sides.
        &[
            Desc {
                src: 0x7800_1F00,
                dst: 0x7800_0000,
                cmd: MEM | 0x200,
            },
            Desc {
                src: 0x7800_2F00,
                dst: 0x0060_1000,
                cmd: dcmd::INC_SRC | dcmd::FLOW_TRG | 0x180,
            },
        ],
        // A read-only source is fine; the device as the source.
        &[
            Desc {
                src: 0x7800_3000,
                dst: 0x7800_0000,
                cmd: MEM | 0x10,
            },
            Desc {
                src: 0x0060_1040,
                dst: 0x7800_0010,
                cmd: dcmd::INC_TRG | dcmd::FLOW_SRC | 0x20,
            },
        ],
    ];
    for c in chains {
        assert_eq!(bulk(&w, c, MAX_OUT), go(&w, c), "{c:?}");
    }
}

#[test]
fn the_bulk_form_refuses_as_the_checked_one_does_and_bounds_its_room() {
    let w = world();
    let ok = Desc {
        src: 0x7800_0000,
        dst: 0x7800_0100,
        cmd: MEM | 4,
    };
    // A target in read-only memory, a device not granted, refused flags.
    for (c, e) in [
        (
            Desc {
                src: 0x7800_0000,
                dst: 0x7800_3000,
                cmd: MEM | 4,
            },
            DmaError::NotYours(1),
        ),
        (
            Desc {
                src: 0x7800_0000,
                dst: 0x0060_3000,
                cmd: dcmd::INC_SRC | 4,
            },
            DmaError::NoGrant(1),
        ),
        (
            Desc {
                src: 0x7800_0000,
                dst: 0x7800_0100,
                cmd: MEM | dcmd::END_IRQ | 4,
            },
            DmaError::Flags(1),
        ),
    ] {
        assert_eq!(bulk(&w, &[ok, c], MAX_OUT), Err(e));
        assert_eq!(go(&w, &[ok, c]), Err(e), "the same refusal both ways");
    }
    // Counts: none, and past the most.
    let mut out = vec![[0; 4]; 4];
    assert_eq!(
        translate_bulk(&mut world(), 0, &mut |_| None, &mut out, OUT),
        Err(DmaError::Count)
    );
    assert_eq!(
        translate_bulk(&mut world(), BULK_MOST + 1, &mut |_| None, &mut out, OUT),
        Err(DmaError::Count)
    );
    // A descriptor the game's memory can't give.
    assert_eq!(
        translate_bulk(&mut world(), 3, &mut |_| None, &mut out, OUT),
        Err(DmaError::NotYours(0))
    );
    // More pieces than the kernel's room: refused, never written past it.
    let split = Desc {
        src: 0x7800_1F00,
        dst: 0x7800_0000,
        cmd: MEM | 0x200,
    };
    assert_eq!(bulk(&w, &[split, split], 3), Err(DmaError::TooLong));
    assert_eq!(bulk(&w, &[split, split], 4).map(|v| v.len()), Ok(4));
}

/// A game whose whole megabyte answers at once, as the kernel's sections
/// do: thousands of descriptors from one buffer cost one question.
struct Sections {
    asked: u32,
}

impl GameMemory for Sections {
    fn phys(&mut self, va: u32, write: bool) -> Option<u32> {
        self.span(va, write).map(|s| s.0)
    }
    fn device(&mut self, va: u32) -> Option<(u32, u32)> {
        // The 2700G's register megabyte, named by its physical address.
        (0x0FF0_0000..0x1000_0000)
            .contains(&va)
            .then(|| (va, 0x1000_0000 - va))
    }
    fn span(&mut self, va: u32, _: bool) -> Option<(u32, u32)> {
        self.asked += 1;
        let mb = va & !0xF_FFFF;
        (0x7800_0000..0x7A00_0000).contains(&va).then(|| {
            (
                0xA900_0000 + (mb - 0x7800_0000) + (va - mb),
                0x10_0000 - (va - mb),
            )
        })
    }
}

#[test]
fn a_frames_chain_from_one_buffer_asks_the_memory_once() {
    let mut m = Sections { asked: 0 };
    let chain: Vec<Desc> = (0..BULK_MOST as u32)
        .map(|k| Desc {
            src: 0x7800_0000 + 64 * (k % 1000),
            dst: 0x0FFE_8000,
            cmd: dcmd::INC_SRC | 64,
        })
        .collect();
    let mut out = vec![[0; 4]; BULK_MOST];
    let n = translate_bulk(
        &mut m,
        chain.len(),
        &mut |k| chain.get(k).copied(),
        &mut out,
        OUT,
    )
    .unwrap();
    assert_eq!(n, BULK_MOST);
    assert_eq!(m.asked, 1, "one megabyte, one question");
    assert_eq!(
        out[999],
        [
            OUT + 16 * 1000,
            0xA900_0000 + 64 * 999,
            0x0FFE_8000,
            dcmd::INC_SRC | 64
        ]
    );
    assert_eq!(out[n - 1][0], STOP);
}

/// [`Sections`] with its device questions counted too.
struct Counted {
    inner: Sections,
    devices: u32,
}

impl GameMemory for Counted {
    fn phys(&mut self, va: u32, write: bool) -> Option<u32> {
        self.inner.phys(va, write)
    }
    fn device(&mut self, va: u32) -> Option<(u32, u32)> {
        self.devices += 1;
        self.inner.device(va)
    }
    fn span(&mut self, va: u32, write: bool) -> Option<(u32, u32)> {
        self.inner.span(va, write)
    }
}

#[test]
fn a_chain_alternating_between_buffers_asks_each_buffer_and_the_window_once() {
    // The runner's frame chain: a strip's header and end from its table of
    // constants, its corners from the frame's words, a third buffer now
    // and then; every target the TA's window. One kept run asked the
    // memory on every other descriptor and the grants on every one.
    let mut m = Counted {
        inner: Sections { asked: 0 },
        devices: 0,
    };
    // (one kept run asked on every other descriptor: about 1,500 times)
    let bufs = [0x7800_0000u32, 0x7840_0000, 0x7900_0000];
    let chain: Vec<Desc> = (0..3000u32)
        .map(|k| Desc {
            src: bufs[(k % 2 + u32::from(k % 97 == 0)) as usize] + 32 * (k % 500),
            dst: 0x0FFE_8000 + 4 * (k % 8),
            cmd: dcmd::INC_SRC | 32,
        })
        .collect();
    let mut out = vec![[0; 4]; chain.len()];
    let n = translate_bulk(
        &mut m,
        chain.len(),
        &mut |k| chain.get(k).copied(),
        &mut out,
        OUT,
    )
    .unwrap();
    assert_eq!(n, chain.len(), "no descriptor split");
    // A run is kept from the first address asked to its megabyte's end:
    // the two that alternate asked at their first touch and once more at
    // their lowest; the third, now and then, each time it comes (31
    // times), and the run it pushed out once after it.
    assert!(
        m.inner.asked <= 4 + 2 * 31,
        "{} questions",
        m.inner.asked
    );
    assert_eq!(m.devices, 1, "one window, one question");
    // Every descriptor as the plain walk gives it.
    for (k, d) in chain.iter().enumerate() {
        let mb = d.src & !0xF_FFFF;
        let want_src = 0xA900_0000 + (mb - 0x7800_0000) + (d.src - mb);
        assert_eq!(out[k][1..], [want_src, d.dst, d.cmd], "descriptor {k}");
    }
}

#[test]
fn a_kept_read_run_is_never_given_for_a_write() {
    // world()'s fourth page is read only: kept as a source, then asked as
    // a target, the kept run must not answer (refused as before).
    let w = world();
    let chain = [
        Desc {
            src: 0x7800_3000,
            dst: 0x7800_0000,
            cmd: MEM | 0x10,
        },
        Desc {
            src: 0x7800_0000,
            dst: 0x7800_3010,
            cmd: MEM | 0x10,
        },
    ];
    assert_eq!(bulk(&w, &chain, MAX_OUT), Err(DmaError::NotYours(1)));
    assert_eq!(go(&w, &chain), Err(DmaError::NotYours(1)));
}
