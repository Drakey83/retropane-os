//! ARMv5 / XScale page-table descriptors: pure encoding and decoding.
//!
//! Facts from the ARM Architecture Reference Manual (ARMv5, "Virtual memory
//! system architecture") and the Intel XScale Core Developer's Manual, with
//! the MMU's S and R bits clear (as `rp-hal-pxa27x` configures it):
//!
//! - First level: 4096 word entries, one per 1 MiB. `0b01` = coarse page
//!   table (base in bits 31:10), `0b10` = section (base in bits 31:20).
//!   Domain in bits 8:5. On XScale, bit 4 must be 0 (it is "should be one" on
//!   other ARMv5 cores; Linux clears it for XScale too).
//! - Coarse second-level tables: 256 word entries (1 KiB), one per 4 KiB.
//!   `0b10` = small page (4 KiB, base in 31:12), `0b01` = large page (64 KiB,
//!   base in 31:16, replicated in 16 consecutive, 16-aligned entries). Four
//!   access-permission fields (one per 1 KiB subpage) in bits 11:4; RetroPane
//!   always sets all four the same. C = bit 3, B = bit 2. `0b11` in a coarse
//!   table is the XScale's *extended small page* (4 KiB, base in 31:12, one
//!   AP field in bits 5:4, TEX in bits 9:6 with X = bit 6): RetroPane writes
//!   it only for a write-allocate page, the one policy a plain small page
//!   can't say.
//! - AP (S = R = 0): `00` no access, `01` privileged read/write only, `10`
//!   privileged read/write and user read-only, `11` read/write for all.
//!
//! ARMv5 has **no execute-never bit**: any readable page can be executed.
//! RetroPane's W^X therefore means "code is never writable"; it cannot stop a
//! process executing its own data (see ADR-0008).

/// Cache policy of a mapping.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Cache {
    /// Write-back, cacheable, bufferable: ordinary RAM.
    WriteBack,
    /// Uncached, bufferable: framebuffers and other write-mostly memory.
    WriteCombine,
    /// Uncached, unbuffered: device registers.
    Device,
    /// Write-back that also allocates a line on a write miss: the XScale's
    /// X bit with C and B set (Intel XScale Core Developer's Manual, "Cache
    /// attributes": X = 1, C = 1, B = 1). A section carries X in bit 12; a
    /// 4 KiB page is written as an extended small page ([`l2_small`], X in
    /// bit 6), so a megabyte mapped by pages allocates as a section does.
    /// A large page's encoder writes it as [`Cache::WriteBack`] (RetroPane
    /// maps no large page write-allocate). Game Mode's large region
    /// (G7a-2), as the bare test image's `rt::write_allocate_sections`
    /// measured a gain.
    WriteAllocate,
}

/// The XScale's X bit in a section descriptor (TEX bit 0, bit 12).
pub const SECTION_X: u32 = 1 << 12;
/// The XScale's X bit in an extended small page's descriptor (TEX bit 0,
/// bit 6).
pub const PAGE_X: u32 = 1 << 6;

impl Cache {
    const fn cb(self) -> u32 {
        match self {
            Cache::WriteBack | Cache::WriteAllocate => 0b11 << 2,
            Cache::WriteCombine => 0b01 << 2,
            Cache::Device => 0,
        }
    }

    /// The section descriptor's cache bits: C, B and the X bit.
    const fn section_bits(self) -> u32 {
        match self {
            Cache::WriteAllocate => SECTION_X | self.cb(),
            _ => self.cb(),
        }
    }

    const fn from_cb(cb: u32) -> Self {
        match cb {
            0b11 => Cache::WriteBack,
            0b01 => Cache::WriteCombine,
            _ => Cache::Device,
        }
    }

    /// A section's policy from its descriptor: [`Cache::WriteAllocate`]
    /// only for X, C and B all set (X with other C and B is the mini data
    /// cache or unbuffered coalescing, never written by RetroPane).
    const fn from_section(d: u32) -> Self {
        match Self::from_cb((d >> 2) & 0b11) {
            Cache::WriteBack if d & SECTION_X != 0 => Cache::WriteAllocate,
            c => c,
        }
    }

    /// Whether the policy is one of the two write-back ones (a switch
    /// between them needs no cache maintenance: the lines stay valid and
    /// dirty lines are written back either way).
    #[must_use]
    pub const fn write_back(self) -> bool {
        matches!(self, Cache::WriteBack | Cache::WriteAllocate)
    }
}

/// Hardware access permissions (the AP field).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Ap {
    /// No access in any mode (used to catch first touches, e.g. for
    /// reference tracking).
    None = 0b00,
    /// Kernel read/write, user no access.
    Kernel = 0b01,
    /// Kernel read/write, user read-only.
    UserRead = 0b10,
    /// Read/write for kernel and user.
    UserWrite = 0b11,
}

impl Ap {
    const fn from_bits(b: u32) -> Self {
        match b & 0b11 {
            0b00 => Ap::None,
            0b01 => Ap::Kernel,
            0b10 => Ap::UserRead,
            _ => Ap::UserWrite,
        }
    }

    /// Whether user mode may write.
    #[must_use]
    pub const fn user_writable(self) -> bool {
        matches!(self, Ap::UserWrite)
    }
}

/// The attributes of a page mapping.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Attrs {
    /// Permissions.
    pub ap: Ap,
    /// Cache policy.
    pub cache: Cache,
}

/// Number of ARM domains.
pub const DOMAINS: u32 = 16;

/// A first-level coarse-table descriptor for the 1 KiB-aligned table at
/// `table_phys`, in `domain`.
#[must_use]
pub const fn l1_coarse(table_phys: u32, domain: u32) -> u32 {
    debug_assert!(table_phys & 0x3FF == 0, "coarse tables are 1 KiB aligned");
    debug_assert!(domain < DOMAINS, "no such domain");
    (table_phys & !0x3FF) | (domain << 5) | 0b01
}

/// A first-level section descriptor mapping 1 MiB at `phys`.
#[must_use]
pub const fn l1_section(phys: u32, domain: u32, attrs: Attrs) -> u32 {
    debug_assert!(phys & 0xF_FFFF == 0, "sections are 1 MiB aligned");
    debug_assert!(domain < DOMAINS, "no such domain");
    (phys & 0xFFF0_0000)
        | ((attrs.ap as u32) << 10)
        | (domain << 5)
        | attrs.cache.section_bits()
        | 0b10
}

/// A decoded first-level descriptor.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum L1 {
    /// Unmapped: accesses fault.
    Fault,
    /// Points at a coarse table.
    Coarse {
        /// The table's physical address.
        table_phys: u32,
        /// The domain.
        domain: u32,
    },
    /// A 1 MiB section.
    Section {
        /// Physical base.
        phys: u32,
        /// The domain.
        domain: u32,
        /// Permissions and caching.
        attrs: Attrs,
    },
    /// A fine table: never created by RetroPane.
    Fine,
}

/// Decodes a first-level descriptor.
#[must_use]
pub const fn l1_decode(d: u32) -> L1 {
    let domain = (d >> 5) & 0xF;
    match d & 0b11 {
        0b00 => L1::Fault,
        0b01 => L1::Coarse {
            table_phys: d & !0x3FF,
            domain,
        },
        0b10 => L1::Section {
            phys: d & 0xFFF0_0000,
            domain,
            attrs: Attrs {
                ap: Ap::from_bits(d >> 10),
                cache: Cache::from_section(d),
            },
        },
        _ => L1::Fine,
    }
}

/// The AP field replicated into all four subpages.
const fn ap4(ap: Ap) -> u32 {
    let a = ap as u32;
    (a << 10) | (a << 8) | (a << 6) | (a << 4)
}

/// A second-level small-page (4 KiB) descriptor: a write-allocate page as
/// the XScale's extended small page (`0b11`, one AP field in bits 5:4, X in
/// bit 6), every other policy as a plain small page (`0b10`, AP replicated
/// into its four subpage fields). The two forms map alike; only the
/// extended one has room for X.
#[must_use]
pub const fn l2_small(phys: u32, attrs: Attrs) -> u32 {
    debug_assert!(phys & 0xFFF == 0, "small pages are 4 KiB aligned");
    match attrs.cache {
        Cache::WriteAllocate => {
            (phys & 0xFFFF_F000) | (attrs.ap as u32) << 4 | PAGE_X | attrs.cache.cb() | 0b11
        }
        _ => (phys & 0xFFFF_F000) | ap4(attrs.ap) | attrs.cache.cb() | 0b10,
    }
}

/// A second-level large-page (64 KiB) descriptor: to be written to all 16
/// entries of an aligned group.
#[must_use]
pub const fn l2_large(phys: u32, attrs: Attrs) -> u32 {
    debug_assert!(phys & 0xFFFF == 0, "large pages are 64 KiB aligned");
    (phys & 0xFFFF_0000) | ap4(attrs.ap) | attrs.cache.cb() | 0b01
}

/// Bits of payload a stored descriptor carries ([`l2_stored`]): bits 1:0
/// must stay 00 for the MMU, which leaves 30.
pub const STORED_BITS: u32 = 30;

/// A second-level fault descriptor carrying `payload` (non-zero, under
/// 2^[`STORED_BITS`]): any access faults, and the payload says where the
/// page went.
#[must_use]
pub const fn l2_stored(payload: u32) -> u32 {
    debug_assert!(
        payload != 0 && payload < 1 << STORED_BITS,
        "stored payload out of range"
    );
    payload << 2
}

/// A decoded second-level descriptor.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum L2 {
    /// Unmapped.
    Fault,
    /// Not mapped, but holding a payload in the bits the MMU ignores (a fault
    /// descriptor only needs bits 1:0 = 00): RetroPane stores a compressed
    /// page's handle here ([`l2_stored`]).
    Stored(u32),
    /// A 4 KiB page.
    Small {
        /// Physical base.
        phys: u32,
        /// Permissions and caching.
        attrs: Attrs,
    },
    /// One entry of a 64 KiB page.
    Large {
        /// Physical base of the whole 64 KiB page.
        phys: u32,
        /// Permissions and caching.
        attrs: Attrs,
    },
}

/// Decodes a second-level descriptor. An extended small page (`0b11`)
/// decodes as a small page, [`Cache::WriteAllocate`] when its X, C and B
/// are all set (its other TEX values are never written).
#[must_use]
pub const fn l2_decode(d: u32) -> L2 {
    let attrs = Attrs {
        ap: Ap::from_bits(d >> 4),
        cache: Cache::from_cb((d >> 2) & 0b11),
    };
    match d & 0b11 {
        0b00 if d == 0 => L2::Fault,
        0b00 => L2::Stored(d >> 2),
        0b01 => L2::Large {
            phys: d & 0xFFFF_0000,
            attrs,
        },
        0b10 => L2::Small {
            phys: d & 0xFFFF_F000,
            attrs,
        },
        _ => L2::Small {
            phys: d & 0xFFFF_F000,
            attrs: Attrs {
                cache: match attrs.cache {
                    Cache::WriteBack if d & PAGE_X != 0 => Cache::WriteAllocate,
                    c => c,
                },
                ..attrs
            },
        },
    }
}

/// The Domain Access Control Register value: `client` domains check page
/// permissions (`01`), all others are denied (`00`). Manager mode (`11`,
/// which ignores permissions) is never used.
#[must_use]
pub const fn dacr(client: u32) -> u32 {
    let mut v = 0;
    let mut d = 0;
    while d < DOMAINS {
        if client & (1 << d) != 0 {
            v |= 0b01 << (2 * d);
        }
        d += 1;
    }
    v
}

/// What a data abort's Fault Status Register says happened.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum FaultKind {
    /// No valid descriptor (section or page): demand paging's case.
    Translation,
    /// The descriptor's permissions refused the access.
    Permission,
    /// The domain is set to no access.
    Domain,
    /// Anything else (alignment, external abort, ...), with the status.
    Other(u32),
}

/// Decodes a data abort's FSR: status bits 3:0, extended by XScale bit 10.
#[must_use]
pub const fn classify(fsr: u32) -> FaultKind {
    let status = (fsr & 0xF) | ((fsr >> 6) & 0x10);
    match status {
        0x5 | 0x7 => FaultKind::Translation,
        0xD | 0xF => FaultKind::Permission,
        0x9 | 0xB => FaultKind::Domain,
        s => FaultKind::Other(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAM: Attrs = Attrs {
        ap: Ap::UserWrite,
        cache: Cache::WriteBack,
    };

    #[test]
    fn section_matches_the_hal_bring_up_encoding() {
        // rp-hal-pxa27x::mmu::section(0xA800_0000, Normal) == 0xA800_0C0E:
        // AP = 11, C = B = 1, domain 0, bit 4 clear (XScale).
        assert_eq!(l1_section(0xA800_0000, 0, RAM), 0xA800_0C0E);
        let dev = Attrs {
            ap: Ap::UserWrite,
            cache: Cache::Device,
        };
        assert_eq!(l1_section(0x4000_0000, 0, dev), 0x4000_0C02);
    }

    #[test]
    fn xscale_bit_4_is_never_set() {
        assert_eq!(l1_coarse(0xA800_0400, 15,) & 0x10, 0);
        assert_eq!(l1_section(0xA800_0000, 15, RAM) & 0x10, 0);
    }

    #[test]
    fn coarse_descriptor_layout() {
        // Base 31:10, domain 8:5, type 01.
        assert_eq!(l1_coarse(0xA812_3C00, 3), 0xA812_3C00 | (3 << 5) | 1);
        assert_eq!(
            l1_decode(l1_coarse(0xA812_3C00, 3)),
            L1::Coarse {
                table_phys: 0xA812_3C00,
                domain: 3
            }
        );
    }

    #[test]
    fn small_page_replicates_ap_into_all_subpages() {
        let ro = Attrs {
            ap: Ap::UserRead,
            cache: Cache::WriteBack,
        };
        // AP = 10 in bits 11:10, 9:8, 7:6, 5:4 -> 0xAA0; C B = 11; type 10.
        assert_eq!(l2_small(0xA800_5000, ro), 0xA800_5AAE);
        assert_eq!(
            l2_decode(0xA800_5AAE),
            L2::Small {
                phys: 0xA800_5000,
                attrs: ro
            }
        );
    }

    #[test]
    fn large_page_layout() {
        let d = l2_large(0xA801_0000, RAM);
        assert_eq!(d, 0xA801_0FFD); // AP 11 x4, C B, type 01
        assert_eq!(
            l2_decode(d),
            L2::Large {
                phys: 0xA801_0000,
                attrs: RAM
            }
        );
    }

    #[test]
    fn decode_round_trips_every_attribute() {
        for ap in [Ap::None, Ap::Kernel, Ap::UserRead, Ap::UserWrite] {
            for cache in [
                Cache::WriteBack,
                Cache::WriteCombine,
                Cache::Device,
                Cache::WriteAllocate,
            ] {
                let a = Attrs { ap, cache };
                assert_eq!(
                    l1_decode(l1_section(0x1230_0000, 7, a)),
                    L1::Section {
                        phys: 0x1230_0000,
                        domain: 7,
                        attrs: a
                    }
                );
                // Pages round-trip every policy (write-allocate through
                // the extended small page).
                assert_eq!(
                    l2_decode(l2_small(0x1234_5000, a)),
                    L2::Small {
                        phys: 0x1234_5000,
                        attrs: a
                    }
                );
            }
        }
        assert_eq!(l1_decode(0), L1::Fault);
        assert_eq!(l2_decode(0), L2::Fault);
    }

    #[test]
    fn write_allocate_sets_the_x_bit_on_sections_and_pages() {
        let wa = Attrs {
            ap: Ap::UserWrite,
            cache: Cache::WriteAllocate,
        };
        let wb = Attrs {
            cache: Cache::WriteBack,
            ..wa
        };
        let s = l1_section(0x1230_0000, 7, wa);
        assert_eq!(s, l1_section(0x1230_0000, 7, wb) | SECTION_X);
        assert_eq!(s & 0b1100, 0b1100, "C and B set");
        for cache in [Cache::WriteBack, Cache::WriteCombine, Cache::Device] {
            let d = l1_section(0x1230_0000, 7, Attrs { cache, ..wa });
            assert_eq!(d & SECTION_X, 0, "{cache:?} has no X bit");
        }
        // A page: the extended small page, one AP field (11 in bits 5:4),
        // X in bit 6, C and B, type 11; its address untouched.
        assert_eq!(
            l2_small(0x1234_5000, wa),
            0x1234_5000 | 0x30 | PAGE_X | 0b1100 | 0b11
        );
        assert_eq!(
            l2_decode(l2_small(0x1234_4000, wa)),
            L2::Small {
                phys: 0x1234_4000,
                attrs: wa
            },
        );
        // Every access permission round-trips through the extended form.
        for ap in [Ap::None, Ap::Kernel, Ap::UserRead, Ap::UserWrite] {
            let a = Attrs { ap, ..wa };
            assert_eq!(
                l2_decode(l2_small(0xA000_1000, a)),
                L2::Small {
                    phys: 0xA000_1000,
                    attrs: a
                }
            );
        }
        // Other policies stay plain small pages (type 10, no X).
        for cache in [Cache::WriteBack, Cache::WriteCombine, Cache::Device] {
            let d = l2_small(0x1234_5000, Attrs { cache, ..wa });
            assert_eq!(d & 0b11, 0b10, "{cache:?} a plain small page");
        }
        // An extended page with X but C and B not both set keeps their
        // meaning (never written).
        assert_eq!(
            l2_decode(0x1234_5000 | 0x30 | PAGE_X | 0b0100 | 0b11),
            L2::Small {
                phys: 0x1234_5000,
                attrs: Attrs {
                    cache: Cache::WriteCombine,
                    ..wa
                }
            }
        );
        // A large page has no X here: written as write-back.
        assert_eq!(l2_large(0x1234_0000, wa), l2_large(0x1234_0000, wb));
    }

    #[test]
    fn x_without_c_and_b_is_not_write_allocate() {
        // X with C=1 B=0 (the mini data cache) and X with C=0 B=1 are
        // never written; read, they keep their C and B meaning.
        let base = 0x1230_0000 | 0b10;
        assert_eq!(
            l1_decode(base | SECTION_X | 0b1000),
            L1::Section {
                phys: 0x1230_0000,
                domain: 0,
                attrs: Attrs {
                    ap: Ap::None,
                    cache: Cache::Device
                }
            }
        );
        let L1::Section { attrs, .. } = l1_decode(base | SECTION_X | 0b0100) else {
            panic!("a section");
        };
        assert_eq!(attrs.cache, Cache::WriteCombine);
        assert!(Cache::WriteAllocate.write_back() && Cache::WriteBack.write_back());
        assert!(!Cache::WriteCombine.write_back() && !Cache::Device.write_back());
    }

    #[test]
    fn stored_entries_fault_and_keep_their_payload() {
        let d = l2_stored(0x0ABC_DEF1);
        assert_eq!(d & 0b11, 0, "a fault descriptor to the MMU");
        assert_eq!(l2_decode(d), L2::Stored(0x0ABC_DEF1));
        assert_eq!(l2_decode(l2_stored(1)), L2::Stored(1));
    }

    #[test]
    #[should_panic(expected = "1 KiB aligned")]
    fn misaligned_tables_are_refused() {
        let _ = l1_coarse(0xA800_0200, 0);
    }

    #[test]
    fn fault_status_codes() {
        // ARM ARM, "Fault status": 0b0101/0b0111 translation (section/page),
        // 0b1101/0b1111 permission, 0b1001/0b1011 domain.
        assert_eq!(classify(0x5), FaultKind::Translation);
        assert_eq!(classify(0x7), FaultKind::Translation);
        assert_eq!(classify(0xD), FaultKind::Permission);
        assert_eq!(classify(0xF), FaultKind::Permission);
        assert_eq!(classify(0x9), FaultKind::Domain);
        assert_eq!(classify(0xB), FaultKind::Domain);
        assert_eq!(classify(0x1), FaultKind::Other(1)); // alignment
        // The domain number in bits 7:4 doesn't change the kind.
        assert_eq!(classify(0x37), FaultKind::Translation);
        // XScale's bit 10 extends the status: 0x400 | 0x6 = imprecise abort.
        assert_eq!(classify(0x406), FaultKind::Other(0x16));
    }

    #[test]
    fn dacr_sets_client_bits_only() {
        assert_eq!(dacr(0), 0);
        assert_eq!(dacr(1), 0b01);
        assert_eq!(dacr((1 << 0) | (1 << 15)), 0x4000_0001);
    }
}
