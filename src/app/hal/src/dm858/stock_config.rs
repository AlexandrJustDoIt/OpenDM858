// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The HY3131's row (52 bytes: 26 register and value pairs) and the relays' byte (the 595's) of every function and
//! range.
//!
//! Recovered from a static analysis of the stock's `blueDamsel`: `CRIGOL_ADC::RIGOL_ADC_UpdateConfig` (0x9adf4) and
//! `ADCInitial` (0x9a7f0), with its tables, selectors and patches from `.rodata` (docs/dm858-blueDamsel-re.md). Where
//! what we write differs from the stock's, the place says why; the bytes of every range are in docs/dm858-595-map.md.
//! The 595's latch cannot be read back: its state is what was written last (`stock_hw`).

use super::frontend::DcvInput;

/// 52-byte HY3131 config buffer (26 pairs of {reg, val}) + computed 595 byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockConfig {
    /// 26 pairs `[reg<<0, val]` in the order written by `ADCInitial` (register field, not shifted).
    /// `buf[2*i] = reg`, `buf[2*i+1] = val`.
    pub hy3131: [u8; 52],
    /// Computed 595 mode byte (`sl` / `m_595Mode` candidate), MSB-first, Qn=bn.
    pub m595: u8,
}

/// Inputs mirroring what `UpdateConfig` uses from `CRIGOL_ADC` state and `structFuncConfig`.
///
/// The values as they affect the recovered algorithm; what sets some of the fields in the stock was not traced.
/// [`stock_input`] fills them in for a function and range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StockInput {
    /// `structFuncConfig.range` (cfg+12), concrete range index (>=0). -1 means early return in stock.
    pub range: i32,
    /// `structFuncConfig.cfg_type` (cfg+24), 0..10 selects TBH1/TBH2 paths.
    pub cfg_type: i32,
    /// `structFuncConfig` +4, the function's top range, compared with range in type2/type3 index selection.
    pub cfg4: i32,
    /// `structFuncConfig` +16, index into the patch table of type2's path (the stock's type4 and type5 too).
    pub cfg16: i32,
    /// `structFuncConfig` +20, index into patch tables for type0/1/3/9/10 paths.
    pub cfg20: i32,
    /// this+72: DC volts' input impedance (the stock's "10G"), on type0's ranges 0 and 1. Ours is set by [`row_for`].
    pub flag72: bool,
    /// this+92: `m_Is858`, in type2/type3 index selection.
    pub flag92: bool,
    /// this+96: the board's configuration version (`CFG_VER` of productconfig.ini, `RIGOL_ADC_SetCfgVer`), not 0:
    /// the DC volt 100 mV and 1 V ranges take the T52954 rows instead of T528EC's (they differ in R20, the
    /// comparator's input, and R23 bit 2, AD1RLBUF).
    pub flag96: bool,
}

/// Errors from stock config computation / safety checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockError {
    /// Range -1 not supported for config computation (stock early return).
    AutoRangeUnresolved,
    /// Range index out of supported bounds for this path.
    RangeOutOfBounds,
    /// cfg_type not in 0..10 for defined TBH paths in a context requiring it.
    UnsupportedCfgType,
    /// No config produced (e.g. default TBH2 path).
    NoConfig,
}

impl core::fmt::Display for StockError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::AutoRangeUnresolved => f.write_str("autorange unresolved (range -1)"),
            Self::RangeOutOfBounds => f.write_str("range out of bounds for stock config path"),
            Self::UnsupportedCfgType => f.write_str("unsupported cfg_type"),
            Self::NoConfig => f.write_str("no config produced for this path"),
        }
    }
}

// ---- extracted .rodata tables/selectors/patches ----
// (named by their addresses, a row of the stock's own table to a line, as compared by eye: rustfmt leaves them as they
// are. Each ends where its own rows do: in the stock the next table follows right behind it)

#[rustfmt::skip]
pub const SEL_53144: [u8; 5] = [0x03,0x03,0x07,0x07,0x07];
#[rustfmt::skip]
pub const SEL_53149: [u8; 5] = [0x00,0x04,0x04,0x04,0x04];
#[rustfmt::skip]
pub const SEL_5314E: [u8; 6] = [0x1e,0x1e,0x2e,0x2e,0x06,0x06];
#[rustfmt::skip]
pub const SEL_53154: [u8; 7] = [0x02,0x02,0x02,0x02,0x02,0x02,0x02];
#[rustfmt::skip]
pub const SEL_5315B: [u8; 8] = [0x02,0x02,0x02,0x02,0x02,0x02,0x02,0x02];

#[rustfmt::skip]
pub const PATCH_528E4: [u8; 2] = [0x00,0x10];
#[rustfmt::skip]
pub const PATCH_528E6: [u8; 3] = [0x02,0x02,0x02];
#[rustfmt::skip]
pub const PATCH_528E9: [u8; 3] = [0x30,0x20,0x20];

#[rustfmt::skip]
pub const BLOCK_52710: [u8; 52] = [0x14,0x70,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0xde,0x22,0xa4,0x23,0x93,0x24,0x85,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x80,0x2b,0x00,0x2c,0x08,0x2d,0x00,0x2e,0x00,0x2f,0x8e,0x30,0x80,0x31,0xc2,0x32,0x3c,0x33,0x2c,0x34,0x00,0x35,0x00,0x36,0x00];
#[rustfmt::skip]
pub const T528EC: [[u8; 52]; 2] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x35,0x25,0x01,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x08,0x2f,0x81,0x30,0x80,0x31,0xc7,0x32,0x3c,0x33,0x60,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x85,0x25,0x00,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x08,0x2f,0x81,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
];
#[rustfmt::skip]
pub const T52A58: [[u8; 52]; 5] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xf6,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x52,0x25,0xd0,0x26,0xb0,0x27,0x95,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x08,0x2f,0x91,0x30,0x80,0x31,0xc7,0x32,0x3a,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xf6,0x21,0xdd,0x22,0x04,0x23,0x03,0x24,0x52,0x25,0xd0,0x26,0xb0,0x27,0x95,0x28,0x31,0x29,0xf8,0x2a,0x22,0x2b,0x00,0x2c,0x00,0x2d,0xd0,0x2e,0x88,0x2f,0xa0,0x30,0x9c,0x31,0xc7,0x32,0x38,0x33,0x20,0x34,0x00,0x35,0x50,0x36,0x0c],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xf6,0x21,0xdd,0x22,0x04,0x23,0x03,0x24,0x52,0x25,0xd0,0x26,0xb0,0x27,0x95,0x28,0x31,0x29,0xf8,0x2a,0x22,0x2b,0x00,0x2c,0x00,0x2d,0x0d,0x2e,0x28,0x2f,0xa0,0x30,0x80,0x31,0xc7,0x32,0x38,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xf6,0x21,0xdd,0x22,0x04,0x23,0x03,0x24,0x52,0x25,0x11,0x26,0xa0,0x27,0x95,0x28,0x31,0x29,0xf8,0x2a,0x22,0x2b,0x00,0x2c,0xd0,0x2d,0x00,0x2e,0x28,0x2f,0xa0,0x30,0x80,0x31,0xc7,0x32,0x38,0x33,0x2c,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xf6,0x21,0xdd,0x22,0x04,0x23,0x03,0x24,0x52,0x25,0x10,0x26,0xa0,0x27,0x95,0x28,0x31,0x29,0xf8,0x2a,0x22,0x2b,0x00,0x2c,0xd0,0x2d,0x00,0x2e,0x28,0x2f,0xa0,0x30,0x80,0x31,0xc7,0x32,0x38,0x33,0x2c,0x34,0x00,0x35,0x50,0x36,0x0c],
];

#[rustfmt::skip]
pub const BLOCK_53110: [u8; 52] = [0x14,0x70,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x8b,0x24,0x8d,0x25,0x10,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x08,0x2d,0x00,0x2e,0x40,0x2f,0x86,0x30,0x80,0x31,0xe2,0x32,0x33,0x33,0xa0,0x14,0x70,0x1e,0x00,0x1f,0x00];

#[rustfmt::skip]
pub const T52E34: [[u8; 52]; 7] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x93,0x24,0x35,0x25,0x20,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x40,0x2c,0x06,0x2d,0x00,0x2e,0x44,0x2f,0x94,0x30,0x80,0x31,0xd2,0x32,0x3c,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x93,0x24,0x85,0x25,0x20,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x40,0x2c,0x60,0x2d,0x00,0x2e,0x44,0x2f,0x94,0x30,0x80,0x31,0xd3,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x17,0x23,0x93,0x24,0x85,0x25,0x20,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x40,0x2c,0x00,0x2d,0x06,0x2e,0x44,0x2f,0x94,0x30,0x80,0x31,0xd3,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x20,0x21,0xcf,0x22,0x17,0x23,0x90,0x24,0x85,0x25,0x10,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x60,0x2e,0x00,0x2f,0x94,0x30,0x80,0x31,0xd2,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x20,0x21,0xcf,0x22,0x17,0x23,0x80,0x24,0x85,0x25,0x20,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x06,0x2f,0x94,0x30,0x80,0x31,0xd2,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x17,0x23,0x93,0x24,0x85,0x25,0x00,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x00,0x2b,0x08,0x2c,0x00,0x2d,0x80,0x2e,0x80,0x2f,0x86,0x30,0x80,0x31,0xd0,0x32,0x3c,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x93,0x24,0x85,0x25,0x00,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x00,0x2b,0x08,0x2c,0x00,0x2d,0x00,0x2e,0x80,0x2f,0x86,0x30,0x80,0x31,0xd0,0x32,0x3c,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
];
#[rustfmt::skip]
pub const T52FA0: [[u8; 52]; 7] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x17,0x23,0x93,0x24,0x37,0x25,0x10,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x40,0x2c,0x06,0x2d,0x00,0x2e,0x44,0x2f,0x94,0x30,0x80,0x31,0xd2,0x32,0x3e,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x93,0x24,0xa7,0x25,0x20,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x40,0x2c,0x60,0x2d,0x00,0x2e,0x44,0x2f,0x94,0x30,0x80,0x31,0xd3,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x17,0x23,0x93,0x24,0xa7,0x25,0x20,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x40,0x2c,0x00,0x2d,0x06,0x2e,0x44,0x2f,0x94,0x30,0x80,0x31,0xd3,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x90,0x24,0xa7,0x25,0x10,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x60,0x2e,0x00,0x2f,0x94,0x30,0x80,0x31,0xd2,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x90,0x24,0xa7,0x25,0x10,0x26,0x00,0x27,0x55,0x28,0x00,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x06,0x2f,0x94,0x30,0x80,0x31,0xd2,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x17,0x23,0x93,0x24,0xa7,0x25,0x00,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x00,0x2b,0x08,0x2c,0x00,0x2d,0x80,0x2e,0x80,0x2f,0x86,0x30,0x80,0x31,0xd0,0x32,0x3c,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0xc0,0x21,0xcf,0x22,0x16,0x23,0x93,0x24,0xa7,0x25,0x00,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x00,0x2b,0x08,0x2c,0x00,0x2d,0x00,0x2e,0x80,0x2f,0x86,0x30,0x80,0x31,0xd0,0x32,0x3c,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
];
#[rustfmt::skip]
pub const T52B5C: [[u8; 52]; 7] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x14,0x23,0x88,0x24,0x35,0x25,0x21,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x14,0x23,0x88,0x24,0x95,0x25,0x21,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x14,0x23,0x88,0x24,0x35,0x25,0x21,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x14,0x23,0x88,0x24,0x95,0x25,0x21,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x35,0x25,0x31,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x95,0x25,0x31,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x35,0x25,0x31,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x80,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0xa0,0x14,0x00,0x1e,0x00,0x1f,0x00],
];
#[rustfmt::skip]
pub const T52CC8: [[u8; 52]; 7] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x52,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x00,0x25,0x93,0x26,0x80,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x92,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x52,0x25,0x90,0x26,0x80,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x52,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x00,0x25,0x93,0x26,0x80,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x92,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x52,0x25,0x90,0x26,0x80,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x52,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x00,0x25,0xd3,0x26,0x90,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x92,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x52,0x25,0xd0,0x26,0x90,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x92,0x21,0xdd,0x22,0x07,0x23,0x03,0x24,0x52,0x25,0xd1,0x26,0x80,0x27,0x25,0x28,0x11,0x29,0xf8,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x90,0x30,0x80,0x31,0xc7,0x32,0x3d,0x33,0x28,0x14,0x00,0x1e,0x00,0x1f,0x00],
];
#[rustfmt::skip]
pub const T52744: [[u8; 52]; 8] = [
    [0x14,0x10,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0x21,0x22,0x14,0x23,0x0b,0x24,0x52,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x08,0x2e,0x00,0x2f,0x9a,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x34,0x00,0x35,0x00,0x36,0x00],
    [0x14,0x10,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0x21,0x22,0x14,0x23,0x0b,0x24,0x52,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x08,0x2e,0x00,0x2f,0x9a,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x34,0x00,0x35,0x00,0x36,0x00],
    [0x14,0x10,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0x21,0x22,0x14,0x23,0x0b,0x24,0x52,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x08,0x2e,0x00,0x2f,0x9a,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x34,0x00,0x35,0x00,0x36,0x00],
    [0x14,0x10,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0x42,0x22,0x14,0x23,0x0b,0x24,0x52,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x80,0x2d,0x00,0x2e,0x00,0x2f,0x8e,0x30,0x80,0x31,0xc2,0x32,0x33,0x33,0x20,0x14,0x10,0x1e,0x00,0x1f,0x00],
    [0x14,0x10,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0x42,0x22,0x14,0x23,0x0b,0x24,0x52,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x80,0x2d,0x00,0x2e,0x00,0x2f,0x8e,0x30,0x80,0x31,0xc2,0x32,0x33,0x33,0x20,0x14,0x10,0x1e,0x00,0x1f,0x00],
    [0x14,0x10,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0x42,0x22,0x14,0x23,0x0b,0x24,0x52,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x08,0x2d,0x00,0x2e,0x00,0x2f,0x8e,0x30,0x80,0x31,0xc2,0x32,0x33,0x33,0x20,0x14,0x10,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0xde,0x22,0xa4,0x23,0x93,0x24,0x85,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x80,0x2d,0x00,0x2e,0x00,0x2f,0x86,0x30,0x80,0x31,0xc1,0x32,0x33,0x33,0x2c,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x72,0x21,0xde,0x22,0xa4,0x23,0x93,0x24,0x85,0x25,0x11,0x26,0x00,0x27,0x55,0x28,0x55,0x29,0x00,0x2a,0x80,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x00,0x2f,0x86,0x30,0x80,0x31,0xc1,0x32,0x33,0x33,0x2c,0x34,0x00,0x35,0x00,0x36,0x00],
];
#[rustfmt::skip]
pub const T52954: [[u8; 52]; 5] = [
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x60,0x21,0x00,0x22,0x17,0x23,0x8c,0x24,0x35,0x25,0x01,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x08,0x2f,0x81,0x30,0x80,0x31,0xc7,0x32,0x3c,0x33,0x60,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x60,0x21,0x00,0x22,0x17,0x23,0x8c,0x24,0x85,0x25,0x00,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x00,0x2b,0x00,0x2c,0x00,0x2d,0x00,0x2e,0x08,0x2f,0x81,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x60,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x01,0x25,0x01,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x22,0x2b,0x00,0x2c,0x00,0x2d,0x90,0x2e,0x28,0x2f,0xa0,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x60,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x01,0x25,0x01,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x22,0x2b,0x00,0x2c,0x00,0x2d,0x09,0x2e,0x28,0x2f,0xa0,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
    [0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x60,0x21,0x00,0x22,0x17,0x23,0x88,0x24,0x01,0x25,0x01,0x26,0x00,0x27,0x55,0x28,0x31,0x29,0x00,0x2a,0x22,0x2b,0x00,0x2c,0x90,0x2d,0x00,0x2e,0x28,0x2f,0xa0,0x30,0x80,0x31,0xc7,0x32,0x33,0x33,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00],
];

// ---- helpers ----

/// Q1 of the relay byte: on, it lets a DC voltage on the V jack into the front end.
const Q1: u8 = 0x02;

/// DC current's relay byte from the stock's: without Q1, on every range.
///
/// With Q1 on - as the stock has it on every current range - a voltage on the V jack gets into the reading. Measured
/// with 5 V on the jack and 9 mA through the current jack, against a 34461A in series: the top range, where auto
/// range starts, read an overload that auto range then never came down from; the 1 A range read double; the
/// 100 mA range read 0.48 % high. With Q1 off they read the current (the 100 mA range to 0.02 %), and with nothing
/// on the V jack the top range reads the same either way, as the 10 mA range does with the 5 V there.
///
/// Why it works, from a traced board: Q1's relay is the V jack's AC/DC coupling. With Q1 at 0 it is pulled in and the
/// jack sits behind a 100 nF capacitor, so its DC cannot reach the front end; an AC voltage there still can, and the
/// divider's tap in the row keeps that out (`TAP_10K`).
fn dc_current_byte(stock: u8) -> u8 {
    stock & !Q1
}

fn sel_byte(sel: &[u8], idx: usize) -> Option<u8> {
    sel.get(idx).copied()
}
fn patch_byte(p: &[u8], idx: i32) -> u8 {
    if idx < 0 {
        return 0;
    }
    p.get(idx as usize).copied().unwrap_or(0)
}

/// Compute (595 byte, optional 52B HY3131 config, whether ADCInitial should run conceptually)
/// following `CRIGOL_ADC_UpdateConfig`.
///
/// Returns `Ok(StockConfig)` when a config buffer is produced. For the TBH2 default path (9b26c)
/// stock logs and does not call ADCInitial nor update 595; we return `Err(NoConfig)`.
pub fn compute(input: &StockInput) -> Result<StockConfig, StockError> {
    if input.range < 0 {
        return Err(StockError::AutoRangeUnresolved);
    }
    let r = input.range as usize;
    let ct = input.cfg_type;

    // TBH1: select 595 byte sl and dispatch
    let (sl, path): (u8, u8) = match ct {
        0 => {
            let s = if r <= 1 && input.flag72 {
                0x43
            } else {
                sel_byte(&SEL_53144, r).ok_or(StockError::RangeOutOfBounds)?
            };
            (s, 0)
        }
        1 => (sel_byte(&SEL_53149, r).ok_or(StockError::RangeOutOfBounds)?, 1),
        2 => (dc_current_byte(sel_byte(&SEL_5314E, r).ok_or(StockError::RangeOutOfBounds)?), 2),
        // ACI routes the same shunts as DCI (the stock observations show 1e/2e/06 there, not the
        // all-02 SEL_53154 the RE defaults to): the current's way in is the same for AC and DC.
        3 => (sel_byte(&SEL_5314E, r).ok_or(StockError::RangeOutOfBounds)?, 3),
        4 => (sel_byte(&SEL_53154, r).ok_or(StockError::RangeOutOfBounds)?, 4),
        5 => (sel_byte(&SEL_53154, r).ok_or(StockError::RangeOutOfBounds)?, 5),
        6 => (sel_byte(&SEL_5315B, r).ok_or(StockError::RangeOutOfBounds)?, 6),
        // CONT/DIODE: RE computes sl=0, but stock observations show settled 0x02.
        7 => (0x02, 7),
        8 => (0x02, 8),
        9 => (sel_byte(&SEL_53149, r).ok_or(StockError::RangeOutOfBounds)?, 9),
        10 => (sel_byte(&SEL_53149, r).ok_or(StockError::RangeOutOfBounds)?, 10),
        // SENSOR (a thermocouple): DC volts' 100 mV row and byte. The stock's log has DC volts as its real function,
        // and its byte settles at 0x03, that of the 100 mV and the 1 V range (docs/dm858-595-map.md)
        11 => (sel_byte(&SEL_53144, 0).ok_or(StockError::RangeOutOfBounds)?, 0),
        _ => (0, 255),
    };

    let mut buf: [u8; 52];

    match path {
        0 => {
            // type0: 9afd0 / 9b1a0 / 9b1a8
            // base R = 52954 + range*52 (T52954 indexed by range)
            let base_r = T52954.get(r).ok_or(StockError::RangeOutOfBounds)?;
            if r < 2 {
                let base = if !input.flag96 { &T528EC[r] } else { base_r };
                buf = *base;
            } else {
                buf = *base_r;
            }
            if r < 2 && input.flag72 {
                // buf[11] = (buf[11] & 0xE0) | 0x06; buf[45] &= 0xF3
                buf[11] = (buf[11] & 0xE0) | 0x06;
                buf[45] &= 0xF3;
            } else {
                // 9b228 path
                let p = patch_byte(&PATCH_528E6, input.cfg20);
                buf[45] &= 0xF3;
                buf[11] = (buf[11] & 0xE0) | (p & 1) | 0x02 | (p & 4);
            }
        }
        1 | 9 | 10 => {
            // TBH2 9aef8: T52a58[range], patch reg0x29 by 528e9[cfg+20]
            buf = *T52A58.get(r).ok_or(StockError::RangeOutOfBounds)?;
            let p = patch_byte(&PATCH_528E9, input.cfg20);
            buf[25] = (buf[25] & 0xC7) | 0x20 | (p & 0x18);
        }
        2 => {
            // type2 9afee: block 52b5c with index
            let mut idx = r;
            if !input.flag92 && input.range == input.cfg4 {
                idx = r + 1;
            }
            buf = *T52B5C.get(idx).ok_or(StockError::RangeOutOfBounds)?;
            let p = patch_byte(&PATCH_528E4, input.cfg16);
            // 9b048..9b068 logic
            let mut r3 = buf[11] & 0x0F;
            r3 &= !0x0F; // bic #15
            let r5v = if (p & 0x08) == 0 { r3 + 3 } else { r3 + 11 };
            let r3v = if (p & 0x10) == 0 { r5v & 0xEB } else { r5v | 0x10 };
            buf[11] = r3v;
            buf[45] &= 0xF3;
        }
        3 => {
            // type3 9af5c: block 52cc8 with index, patch 528e9[cfg+20] on reg0x29
            let mut idx = r;
            if !input.flag92 && input.range == input.cfg4 {
                idx = r + 1;
            }
            buf = *T52CC8.get(idx).ok_or(StockError::RangeOutOfBounds)?;
            let p = patch_byte(&PATCH_528E9, input.cfg20);
            buf[25] = (buf[25] & 0xC7) | 0x20 | (p & 0x18);
        }
        // type4 9b082: 0x52e34 + range*52, and type5 9afca: 0x52fa0 + range*52. The stock patches reg 0x22 of both by
        // 528e4[cfg+16]: here the scan rate sets it, as captured ([`rate_r22`])
        4 => buf = *T52E34.get(r).ok_or(StockError::RangeOutOfBounds)?,
        5 => buf = *T52FA0.get(r).ok_or(StockError::RangeOutOfBounds)?,
        6 => {
            // type6 9b118: rows 0..5 of the T52744 block are the RC oscillator ranges; the big
            // ranges run on the 0x52710 base row (its counter ticks — T52744[6]/[7] are AD2
            // rows and the AD1/counter path reads zero there).
            if r <= 5 {
                buf = *T52744.get(r).ok_or(StockError::RangeOutOfBounds)?;
            } else {
                buf = BLOCK_52710;
            }
        }
        7 => {
            // type7 9b278: fixed from 0x52e68, 2-wire's 1 kOhm row, buf[11]=0
            buf = T52E34[1];
            buf[11] = 0;
        }
        8 => {
            // type8 9b2bc: fixed from 0x53110, buf[11]=0x14
            buf = BLOCK_53110;
            buf[11] = 0x14;
        }
        _ => {
            // default TBH2 9b26c: no config
            return Err(StockError::NoConfig);
        }
    }

    Ok(StockConfig { hy3131: buf, m595: sl })
}

/// The rate's AD1 R22 for the ohm rows, captured on a DM858 stock (strace of `blueDamsel`,
/// docs/dm858-hy3131.md): the rate writes the chip **only** in the ohm functions — Slow `0x16`,
/// Medium `0x13`, Fast `0x13` (R22 = AD1OS\[7:5\] AD1CHOP\[4:3\] AD1OSR\[2:0\], chopped at every rate;
/// Medium and Fast share the 4½-digit timing, one row). Everywhere else the stock changes nothing
/// on the bus: the DCV/DCI/ACV/ACI rates are software averaging (the rows keep their own R22),
/// and cont, diode, sensor, freq/period and cap have no rate at all.
pub fn rate_r22(func: u8, rate: u8) -> Option<u8> {
    match func {
        // Ohm2, Ohm4
        4 | 5 => Some(match rate {
            0 => 0x16,
            _ => 0x13,
        }),
        _ => None,
    }
}

/// The HY3131 row and 595 byte a configuration writes: the computed stock row with the scan rate's R22 (the ohm rows)
/// and, with the chopper off, AD1CHOP cleared on the DC and ohm rows. Autorange (-1) has no row.
pub fn row_for(cfg: &super::frontend::Config) -> Result<StockConfig, StockError> {
    if cfg.range < 0 {
        return Err(StockError::AutoRangeUnresolved);
    }
    if cfg.function.is_power() {
        return power_row(cfg);
    }
    let func = cfg.function as u8;
    let mut stock = compute(&stock_input(func, super::range::stock_index(cfg.function, cfg.range)))?;
    // The scan rate sets the AD1 timing (R22) of the ohm rows, as the stock does (docs/dm858-hy3131.md, The rate)
    apply_rate_r22(&mut stock.hy3131, func, cfg.rate as u8);
    if func == 7 {
        set_reg_bits(&mut stock.hy3131, 0x33, SFT1_MASK, CONT_SFT1);
    }
    // Optional: disable AD1CHOP (R22 bits 4:3) for DC/ohm to trade drift for less offset stepping.
    if !cfg.chop && matches!(func, 0 | 2 | 4 | 5) {
        // DCV, DCI, OHM2, OHM4
        for pair in 0..26 {
            if stock.hy3131[2 * pair] == 0x22 {
                stock.hy3131[2 * pair + 1] &= !0x18; // clear AD1CHOP[4:3]
                break;
            }
        }
    }
    // The DC volt input of the 100 mV and 1 V ranges: High takes the divider off the input (Q6), the stock's 0x43
    // for its "10G".
    if func == 0 && cfg.range <= 1 && cfg.dcv_input == DcvInput::High {
        stock.m595 |= Q6_DIVIDER_OFF;
    }
    // The current ranges: the V jack through the divider's 10 kOhm tap. The stock's rows open every tap, and a voltage
    // on the jack stands on SENSE undivided, from where it gets into the amps (docs/components/DCPower.md, The V jack
    // on the current ranges)
    if matches!(func, 2 | 3) {
        for (reg, val) in TAP_10K {
            set_reg_bits(&mut stock.hy3131, reg, 0xff, val);
        }
    }
    // The 100 mV range: the comparator watches OP1's output (the x10 amplifier) with both thresholds at their ends,
    // +-162 mV at the input - where a swing's peaks near the amplifier's clipping (stock_hw's peaks_seen). The row's
    // own R20 selects an input for a comparator it leaves off.
    if func == 0 && cfg.range == 0 {
        set_reg_bits(&mut stock.hy3131, 0x20, 0xff, CMP_ON_OP1O);
        set_reg_bits(&mut stock.hy3131, 0x21, 0xff, 0x00);
    }
    // AC volts and AC current, and the counters on AC volts' row: the peak hold keeps AD2's highest and lowest sample
    // (stock_hw's AC peaks watch, counter::Input)
    if matches!(func, 1 | 3 | 9 | 10) {
        set_reg_bits(&mut stock.hy3131, 0x29, ENPKH | PKHSEL_MASK, ENPKH);
    }
    // the counters' comparator starts at the closest thresholds over the range's noise
    if matches!(func, 9 | 10) {
        set_reg_bits(&mut stock.hy3131, 0x21, 0xff, super::counter::thresholds(cfg.range));
    }
    // AD1's pre-filter at rest: on COM where the stock's row leaves it across the supply. Its capacitor would give
    // some of that back for seconds, and DC volts and DC current read high after such a function
    // (docs/dm858-hy3131.md, The pre-filter at rest)
    if reg_of(&stock.hy3131, 0x24).is_some_and(|v| v & SAD1F_MASK == FILTER_ON_SUPPLY) {
        set_reg_bits(&mut stock.hy3131, 0x24, SAD1F_MASK, FILTER_ON_COM);
    }
    Ok(stock)
}

/// Power's row (docs/components/DCPower.md, The set-up): AC current's for the amps' range - the amps on AD2 through
/// OP1, the volts divided by 1000 onto SENSE (`TAP_10K`) - and over it the volts' path: the amplifiers on AGND (R32)
/// until the front end has the converters' zero, the peak hold on AD2's samples (R29). AD3 (R34-R36) is not in the row:
/// the front end starts it with AD2 on one clock edge (`power_start_writes`).
fn power_row(cfg: &super::frontend::Config) -> Result<StockConfig, StockError> {
    let aci = super::frontend::Config { function: super::frontend::WireFunction::Aci, ..*cfg };
    let mut stock = row_for(&aci)?;
    set_reg_bits(&mut stock.hy3131, 0x32, 0xff, POWER_R32_AGND);
    // OP2's negative input as on 100 mA's row, where the volts' path was measured: the 10 mA and 1 A rows switch it
    // (OPS<2>), and the volts read at AD3's rail there
    set_reg_bits(&mut stock.hy3131, 0x25, OPS2, 0);
    set_reg_bits(&mut stock.hy3131, 0x29, ENPKH | PKHSEL_MASK, ENPKH);
    // AD2's reference at 1: AC current's rows from 1 A up set it at a third, and after a start AD2 then often read some
    // 100 counts high, falling over seconds - under the zero taken on AGND in the first second, so each start's amps
    // zero landed on one of two levels (docs/components/DCPower.md, AD2's reference). The amps read fewer counts there
    // by the reference's ratio (`power_drops_ad2rg`).
    set_reg_bits(&mut stock.hy3131, 0x26, AD2RG, 0);
    // AD1 beside them, set up as on DC volts' 1 V range - its rate, reference, input gain and pre-filter: with the volts
    // at the load, DC power's, it reads the drop on Sense HI (PB<2>) against COM (PB<3>) by that range's calibration.
    // It runs in all of power: running, it moves AD2's zero some 30 counts and AD3's as many, and the zeros are taken
    // once, in DC power. Without a drop to read its filter stays on COM: an open Sense HI may float to AD1's rail
    let dcv = row_for(&super::frontend::Config {
        function: super::frontend::WireFunction::Dcv,
        range: 1,
        dcv_input: DcvInput::Divider,
        power_sense: false,
        ..*cfg
    })?;
    let dcv_reg = |r: u8| reg_of(&dcv.hy3131, r);
    for r in [0x22, 0x23, 0x28] {
        if let Some(v) = dcv_reg(r) {
            set_reg_bits(&mut stock.hy3131, r, 0xff, v);
        }
    }
    let at_load = cfg.function == super::frontend::WireFunction::DcPower && cfg.power_sense;
    let filter = if at_load { SENSE_AD1_INPUTS } else { FILTER_ON_COM };
    set_reg_bits(&mut stock.hy3131, 0x24, SAD1F_MASK, filter);
    for (r, mask) in [(0x25, AD1IG_MASK), (0x33, SFT1_SAD1I_MASK)] {
        if let Some(v) = dcv_reg(r) {
            set_reg_bits(&mut stock.hy3131, r, mask, v);
        }
    }
    Ok(stock)
}

/// R24's AD1 filter inputs for DC power's volts at the load: SAD1FP PB<2> (Sense HI), SAD1FN PB<3> (COM) - the
/// datasheet's table, the stock's 4-wire rows taking Sense HI on PB<2>. Not Sense LO, PB<5>: Rigol allows that jack 2 V
/// from LO, and a clip on the load's plus end puts the whole supply on it. `SAD1F_MASK` leaves SDIO (bit 3) as it is.
const SENSE_AD1_INPUTS: u8 = 0xa5;
const SAD1F_MASK: u8 = 0xf7;
/// The same inputs both on PB<3>, COM: the filter at rest. The stock's rows that leave AD1 off have them on VDDA and
/// VSSA, or both on SENSE.
const FILTER_ON_COM: u8 = 0xb5;
const FILTER_ON_SUPPLY: u8 = 0x52;
/// R25's AD1IG (bits 5-4), AD1's input gain; R33's SFT1 and SAD1I (bits 3-0), AD1's pre-filter and input.
const AD1IG_MASK: u8 = 0x30;
const SFT1_SAD1I_MASK: u8 = 0x0f;

/// Power runs AD2's reference at 1 where AC current's row for the amps range sets it at a third (1 A and up): AD2 reads
/// fewer counts by the reference's ratio than in that row, whose calibration is power's amps scale.
pub fn power_drops_ad2rg(range: i8) -> bool {
    use super::frontend::{Config, WireFunction, WireRate};
    let aci = Config {
        function: WireFunction::Aci,
        range,
        rate: WireRate::Medium,
        sensor: super::sensor::SensorType::TcK,
        chop: true,
        dcv_input: DcvInput::default(),
        power_sense: false,
    };
    row_for(&aci).ok().and_then(|row| reg_of(&row.hy3131, 0x26)).is_some_and(|v| v & AD2RG != 0)
}

/// AD2's reference ratio by the datasheet (reference gains 1 and 1/3); the unit's own comes from the power calibration
/// (`calibration::POWER_AMPS_RATIO`) - 3.033 on the unit measured.
pub const AD2_REF_RATIO: f64 = 3.0;

/// R26's AD2RG: AD2's reference at a third of its own, three times the counts.
const AD2RG: u8 = 0x10;

/// R25's OPS<2>: OP2's negative input (the pin OP2N or OP2's output).
const OPS2: u8 = 0x02;

/// The divider's 10 kOhm tap onto SENSE and its filter: power's volts path (measured flat: 1.001 at 1 kHz, 0.996 at
/// 5 kHz), and what keeps the V jack out of the current ranges.
const TAP_10K: [(u8, u8); 4] = [(0x2a, 0x22), (0x2d, 0x0d), (0x2e, 0x28), (0x2f, 0xa0)];
/// R32: OP2 on SENSE and OP1 on PB1 - the volts and the amps; both on AGND, for the converters' zero.
pub const POWER_R32_INPUTS: u8 = 0x8d;
pub const POWER_R32_AGND: u8 = 0xbb;
/// R34: AD3 on, its reference at 1/3; SVXI (the upper chain on X times Y), SDO23 (the data, low-pass and RMS registers
/// show AD3's side).
pub const ENAD3: u8 = 0x80;
pub const AD3RG: u8 = 0x10;
pub const SVXI: u8 = 0x08;
pub const SDO23: u8 = 0x04;
/// R35: AD3 on OP2's output against AGND, input gain 1. At gain 2 (5Ch, where the path was first measured) every start
/// of AD3 left it some 430 counts high, fading over seconds (measured on the meter: every toggle of ENAD3, whatever the
/// reference gain or the chopper); at gain 1 the most was 54 counts, gone within about a second. Gain 1 takes the volts
/// to 42 V before AD3's rail.
pub const POWER_R35: u8 = 0x54;
/// R36 (SPHACAL): AD2 six AD2 clocks (2.4 us) behind AD3 - the two paths' phase matched at 1 kHz.
pub const POWER_R36: u8 = 0x06;
/// R33's ENOSC: the crystal oscillator.
pub const ENOSC: u8 = 0x20;

/// Power's R34 for the upper chain on X times Y (`xy`) or X squared, the registers and the peak hold showing AD3 (the
/// volts, `volts`) or AD2 (the amps).
pub const fn power_r34(xy: bool, volts: bool) -> u8 {
    ENAD3 | AD3RG | if volts { SDO23 } else { 0 } | if xy { SVXI } else { 0 }
}

/// The writes that start AD2 and AD3 - and AD1, which reads Sense HI for DC power - on one clock edge
/// (docs/components/DCPower.md, Starting the converters): all off, SPHACAL and AD3's input set, the crystal stopped,
/// all enabled, the crystal started - the first edge clocks them all. Without it they start at random against each
/// other: AD2 and AD3 pair the samples of different instants, and AD1's phase against them moves its own zero and
/// AD2's by one of two steps. `r23`, `r26` and `r33` are the row's (AD1 off in R23 leaves it off); `agnd`, the
/// amplifiers on AGND.
pub fn power_start_writes(r23: u8, r26: u8, r33: u8, agnd: bool, xy: bool) -> [(u8, u8); 11] {
    [
        (0x32, if agnd { POWER_R32_AGND } else { POWER_R32_INPUTS }),
        (0x23, r23 & !ENAD1),
        (0x26, 0x00),
        (0x34, 0x00),
        (0x36, POWER_R36),
        (0x35, POWER_R35),
        (0x33, r33 & !ENOSC),
        (0x23, r23),
        (0x26, r26),
        (0x34, power_r34(xy, false)),
        (0x33, r33 | ENOSC),
    ]
}

/// R23's ENAD1: AD1 on.
const ENAD1: u8 = 0x80;

/// R29: the peak hold on (ENPKH), and its input (PKHSEL: 00 is AD2's samples).
pub const ENPKH: u8 = 0x04;
const PKHSEL_MASK: u8 = 0x03;

/// The 595's Q6: set, RL4 lets go and the divider's 10 MOhm is off the V jack.
const Q6_DIVIDER_OFF: u8 = 0x40;
/// R20: the comparator's input on OP1's output (SCMPI = 010) and the comparator on (ENCMP).
pub const CMP_ON_OP1O: u8 = 0x50;

/// R33's SFT1 (bits 3:2): the resistor of AD1's pre-filter - 100 kOhm (00), 10 kOhm (01), 0 or none.
const SFT1_MASK: u8 = 0b11 << 2;
/// Continuity's pre-filter: 10 kOhm, where the stock row has 100 kOhm. Ours: a contact's reading settles with a time
/// constant of some 2 ms in place of 5 ms (measured on the meter, the probes touched: the conversions after a contact
/// fall by half every 1.56 ms where they fell by a quarter), so a short is one within a few conversions; a held short
/// reads the same, the AD1 inputs being buffered (R23).
const CONT_SFT1: u8 = 0b01 << 2;

/// Register `reg`'s value in a row.
pub(super) fn reg_of(hy3131: &[u8; 52], reg: u8) -> Option<u8> {
    (0..26).find(|&i| hy3131[2 * i] == reg).map(|i| hy3131[2 * i + 1])
}

/// Sets the `mask` bits of register `reg`'s pair in a row to `bits`.
fn set_reg_bits(hy3131: &mut [u8; 52], reg: u8, mask: u8, bits: u8) {
    if let Some(pair) = (0..26).find(|&i| hy3131[2 * i] == reg) {
        let v = &mut hy3131[2 * pair + 1];
        *v = (*v & !mask) | (bits & mask);
    }
}

/// Patches the R22 pair (register 0x22) of a computed row to the scan rate's code, on the rows that have one
/// ([`rate_r22`]: the ohms'). Returns the previous value when the row changed.
pub fn apply_rate_r22(hy3131: &mut [u8; 52], func: u8, rate: u8) -> Option<u8> {
    let want = rate_r22(func, rate)?;
    for pair in 0..26 {
        if hy3131[2 * pair] == 0x22 {
            let slot = &mut hy3131[2 * pair + 1];
            let old = *slot;
            *slot = want;
            return if old != want { Some(old) } else { None };
        }
    }
    None
}

/// The stock's inputs for a function (its number) and a range (the stock's, `range::stock_index`). `cfg_type` is the
/// function's number, as in every case that could be compared with a capture (docs/dm858-blueDamsel-re.md, section 6);
/// SENSOR (11), which has no path of its own in `UpdateConfig`, takes DC volts' in [`compute`]. Who sets the other
/// fields in the stock was not traced: they are set here so that the rows come out as captured, and are 0 or false
/// where that asks for nothing.
pub fn stock_input(func: u8, range: u8) -> StockInput {
    StockInput {
        range: range as i32,
        cfg_type: func as i32,
        // cfg+4 is the function's top range (`s32RangeMax`); when it equals `range`, and the meter is no DM858
        // (this[+92]==0), the type2/type3 paths take the row after it (9afee: idx = range+1), the stock's 3 A range.
        // Every range has one row here, so the shift must not trigger.
        cfg4: -1,
        // type2's patch takes cfg+16 to R22: 0x00 leaves DCI unchopped (R22=0x03) and the shunt
        // amp's input offset showed up as ~+19 mA of real offset current through the loop; 0x10
        // sets the chopped R22=0x13, whose ~zero residuals the factory cal zeros imply.
        cfg16: if func == 2 { 1 } else { 0 },
        // type1/3/9/10's patch takes cfg+20 to R29, how many samples the RMS converter's filters take (LPFBW). The
        // stock puts AC volts' and current's rate there: F0h at Slow, E0h, a quarter as many, at Medium and Fast. Here
        // F0h at every rate: E0h's high-pass filter reaches into the signal, 45 Hz reads 4 % high and 30 Hz 22 % low
        cfg20: 0,
        flag72: false,
        flag92: false,
        flag96: super::model::cfg_ver() != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computed row of the stock's `range` with the scan rate applied.
    fn row(func: u8, range: u8, rate: u8) -> StockConfig {
        let mut s = compute(&stock_input(func, range)).unwrap();
        apply_rate_r22(&mut s.hy3131, func, rate);
        s
    }

    /// The R22 value of a row (register 0x22's pair).
    fn r22(s: &StockConfig) -> u8 {
        (0..26).map(|i| (s.hy3131[2 * i], s.hy3131[2 * i + 1])).find(|(r, _)| *r == 0x22).unwrap().1
    }

    /// A voltage on the V jack stays out of the amps: every current and power row has the divider's 10 kOhm tap on
    /// SENSE, and none pulls RL3 in, which would join the jack to the input. DC current has it behind C3 too. Power's
    /// relays are AC current's, and the top ranges' 1 A's.
    #[test]
    fn the_v_jack_stays_out_of_the_current_rows() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        const RL3_RELEASED: u8 = 0x04;
        let row = |function, range| {
            let cfg = Config {
                function,
                range,
                rate: WireRate::Medium,
                sensor: SensorType::TcK,
                chop: true,
                dcv_input: Default::default(),
                power_sense: false,
            };
            row_for(&cfg).unwrap()
        };
        for f in [WireFunction::Dci, WireFunction::Aci, WireFunction::DcPower, WireFunction::AcPower] {
            for range in 0..=6 {
                let r = row(f, range);
                for (reg, val) in TAP_10K {
                    assert_eq!(reg_of(&r.hy3131, reg), Some(val), "{f:?} range {range} R{reg:02x}");
                }
                assert!(r.m595 & RL3_RELEASED != 0, "{f:?} range {range}: {:02x}", r.m595);
                assert_eq!(r.m595 & Q1 == 0, f == WireFunction::Dci, "{f:?} range {range}: {:02x}", r.m595);
                assert_eq!(r.m595 | Q1, row(WireFunction::Aci, range).m595, "{f:?} range {range}");
            }
            assert_eq!(row(f, 6).m595, row(f, 4).m595, "{f:?}: 10 A's relays are 1 A's");
        }
    }

    /// Where AD1 does not read by it, both ends of its pre-filter are on one node, COM or SENSE: left across the
    /// supply, the filter's capacitor puts the next DC reading off for seconds.
    #[test]
    fn the_pre_filter_rests_without_a_voltage() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        const FILTER_ON_SENSE: u8 = 0x00;
        let mut on_com = 0;
        for function in WireFunction::ALL {
            for range in 0..=6 {
                let cfg = Config {
                    function,
                    range,
                    rate: WireRate::Medium,
                    sensor: SensorType::TcK,
                    chop: true,
                    dcv_input: Default::default(),
                    power_sense: false,
                };
                let Ok(row) = row_for(&cfg) else { continue };
                let r = |reg| reg_of(&row.hy3131, reg).unwrap();
                let filter = r(0x24) & SAD1F_MASK;
                let power = matches!(function, WireFunction::DcPower | WireFunction::AcPower);
                let at_rest = r(0x23) & ENAD1 == 0 || power;
                assert_eq!(
                    at_rest,
                    [FILTER_ON_COM, FILTER_ON_SENSE].contains(&filter),
                    "{function:?} {range}: {filter:02x}"
                );
                on_com += u32::from(filter == FILTER_ON_COM);
            }
        }
        assert!(on_com > 30, "AC volts, the counters, capacitance, AC current and power: {on_com}");
    }

    /// Power runs AD1 as DC volts' 1 V range runs it - its rate, reference, input gain and pre-filter - on COM alone, and
    /// DC power with the volts at the load on Sense HI against COM. All else is the same in both functions, and so are
    /// their zeros.
    #[test]
    fn power_runs_ad1_and_reads_sense_hi_at_the_load() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        let cfg = |function, range, power_sense| Config {
            function,
            range,
            rate: WireRate::Medium,
            sensor: SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense,
        };
        let r = |row: &[u8; 52], reg: u8| reg_of(row, reg).unwrap();
        let dcv = row_for(&cfg(WireFunction::Dcv, 1, false)).unwrap().hy3131;
        assert!(r(&dcv, 0x23) & 0x80 != 0, "AD1 on in DC volts' row");
        for range in 0..=6 {
            let amps = row_for(&cfg(WireFunction::Aci, range, false)).unwrap().hy3131;
            let sense = row_for(&cfg(WireFunction::DcPower, range, true)).unwrap();
            let mut at_jacks = row_for(&cfg(WireFunction::DcPower, range, false)).unwrap();
            for power_sense in [false, true] {
                let ac = row_for(&cfg(WireFunction::AcPower, range, power_sense)).unwrap();
                assert_eq!(ac, at_jacks, "range {range}: AC power as DC power at the jacks, the zeros taken there fit");
            }
            assert_eq!(r(&at_jacks.hy3131, 0x24) & SAD1F_MASK, FILTER_ON_COM, "range {range}");
            set_reg_bits(&mut at_jacks.hy3131, 0x24, SAD1F_MASK, SENSE_AD1_INPUTS);
            assert_eq!(at_jacks, sense, "range {range}: the rest either way");
            let s = &sense.hy3131;
            for reg in [0x22, 0x23, 0x28] {
                assert_eq!(r(s, reg), r(&dcv, reg), "range {range} R{reg:02x}");
            }
            assert_eq!(r(s, 0x24) & SAD1F_MASK, SENSE_AD1_INPUTS, "range {range}");
            assert_eq!(r(s, 0x25) & AD1IG_MASK, r(&dcv, 0x25) & AD1IG_MASK, "range {range}");
            assert_eq!(r(s, 0x33) & SFT1_SAD1I_MASK, r(&dcv, 0x33) & SFT1_SAD1I_MASK, "range {range}");
            assert_eq!(
                r(s, 0x33) & !SFT1_SAD1I_MASK,
                r(&amps, 0x33) & !SFT1_SAD1I_MASK,
                "range {range}: OP1 as the amps'"
            );
        }
    }

    /// Power runs AD2's reference at 1 on every row; where AC current's row sets it at a third - 1 A and up - power's
    /// counts are a third of AC current's.
    #[test]
    fn power_runs_ad2_at_its_full_reference() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        let cfg = |function, range| Config {
            function,
            range,
            rate: WireRate::Medium,
            sensor: SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        };
        let r26 = |c: &Config| reg_of(&row_for(c).unwrap().hy3131, 0x26).unwrap();
        for range in 0..=6 {
            let aci = r26(&cfg(WireFunction::Aci, range));
            for f in [WireFunction::DcPower, WireFunction::AcPower] {
                assert_eq!(r26(&cfg(f, range)), aci & !AD2RG, "{f:?} range {range}");
            }
            assert_eq!(power_drops_ad2rg(range), aci & AD2RG != 0, "range {range}");
        }
        assert!(power_drops_ad2rg(4) && power_drops_ad2rg(6), "1 A and 10 A: AC current's rows set it");
        assert!(!power_drops_ad2rg(3), "100 mA: it does not");
    }

    /// The top current ranges: DC current's 3 A is 1 A's row, to the bit; 10 A, and AC current's 3 A, the stock's 10 A
    /// row (index 5).
    #[test]
    fn the_top_current_ranges_take_the_stock_s_rows() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        let ours = |function, range| {
            let cfg = Config {
                function,
                range,
                rate: WireRate::Medium,
                sensor: SensorType::TcK,
                chop: true,
                dcv_input: Default::default(),
                power_sense: false,
            };
            row_for(&cfg).unwrap()
        };
        let (dci, aci) = (WireFunction::Dci, WireFunction::Aci);
        assert_eq!(ours(dci, 5), ours(dci, 4));
        assert_eq!(ours(aci, 5), ours(aci, 6));
        let reg = |function, range, r| reg_of(&ours(function, range).hy3131, r).unwrap();
        assert_eq!([4, 5, 6].map(|range| reg(dci, range, 0x24)), [0x35, 0x35, 0x95]);
        assert_eq!([4, 5, 6].map(|range| reg(aci, range, 0x25)), [0xd3, 0xd0, 0xd0]);
    }

    #[test]
    fn continuity_runs_the_stock_rate_through_a_short_pre_filter() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use crate::dm858::sensor::SensorType;
        for rate in [WireRate::Slow, WireRate::Medium, WireRate::Fast] {
            let cfg = Config {
                function: WireFunction::Cont,
                range: 0,
                rate,
                sensor: SensorType::TcK,
                chop: true,
                dcv_input: Default::default(),
                power_sense: false,
            };
            let row = row_for(&cfg).unwrap();
            let reg = |r: u8| (0..26).map(|i| (row.hy3131[2 * i], row.hy3131[2 * i + 1])).find(|p| p.0 == r).unwrap().1;
            // the stock's AD1 over 256, a result every 1.5625 ms; the pre-filter's 10 kOhm, the rest of R33 the stock's
            assert_eq!((reg(0x22), reg(0x33)), (0x00, 0x24), "{rate:?}");
        }
    }

    #[test]
    fn the_dc_rows_keep_their_own_r22_at_every_rate() {
        // captured on a DM858 stock: the DC rows keep their own R22 (0x02 in the 22:48:16 row)
        // at every rate - the rate is software averaging there (FM_UpdateConfig logs it, the bus
        // stays quiet)
        for rate in 0..3 {
            assert_eq!(r22(&row(0, 2, rate)), 0x02);
        }
    }

    /// DCI keeps the R22 its type2 path computes (0x13, chopped) at every rate: the stock writes
    /// nothing on a current-rate change (captured on a DM858).
    #[test]
    fn the_dci_rows_keep_the_type2_r22_at_every_rate() {
        for rate in 0..3 {
            assert_eq!(r22(&row(2, 1, rate)), 0x13);
            assert_eq!(r22(&row(2, 5, rate)), 0x13);
        }
    }

    #[test]
    fn the_ohm_rows_stay_chopped_at_every_rate() {
        // captured on a DM858 stock: the rate sets the ohm AD1 timing (Slow 0x16, Medium and Fast
        // 0x13 - one 4½-digit row), chopped at every rate
        assert_eq!(r22(&row(4, 2, 0)), 0x16); // 2WR, slow
        assert_eq!(r22(&row(4, 2, 1)), 0x13); // 2WR, medium
        assert_eq!(r22(&row(4, 2, 2)), 0x13); // 2WR, fast
    }

    /// Register 0x24 of a row (the pair index 7; untouched by the rate and the type2 patch).
    fn g24(s: &StockConfig) -> u8 {
        (0..26).map(|i| (s.hy3131[2 * i], s.hy3131[2 * i + 1])).find(|(r, _)| *r == 0x24).unwrap().1
    }

    /// The DCI rows are the 52b5c block's own ranges, a shunt's two in turn through the amplifier (35h) and straight to
    /// the converter (95h). type2's `idx = range + 1` shift (for `range == cfg[+4]` and this[+92]==0) must not fire.
    #[test]
    fn the_dci_rows_map_to_their_own_range() {
        assert_eq!(g24(&row(2, 0, 1)), 0x35); // DCI 100 µA: row A
        assert_eq!(g24(&row(2, 1, 1)), 0x95); // DCI 1 mA: row A'
        assert_eq!(g24(&row(2, 2, 1)), 0x35); // DCI 10 mA: row B
        assert_eq!(g24(&row(2, 3, 1)), 0x95); // DCI 100 mA: row B'
        assert_eq!(g24(&row(2, 4, 1)), 0x35); // DCI 1 A: row B
        assert_eq!(g24(&row(2, 5, 1)), 0x95); // DCI 10 A, the stock's index 5: row B'
    }

    /// The ACI rows are the 52cc8 block's own ranges: 1 A's and the stock's 10 A one differ.
    #[test]
    fn the_aci_rows_map_to_their_own_range() {
        assert_eq!(reg_of(&row(3, 4, 1).hy3131, 0x25), Some(0xd3)); // ACI 1 A
        assert_eq!(reg_of(&row(3, 5, 1).hy3131, 0x25), Some(0xd0)); // ACI 10 A, the stock's index 5
    }

    #[test]
    fn the_rate_leaves_the_other_functions_alone() {
        let mut s = row(1, 1, 2); // ACV: AD2/RMS, the rate does not set AD1
        let before = r22(&s);
        assert_eq!(apply_rate_r22(&mut s.hy3131, 1, 0), None);
        assert_eq!(r22(&s), before);
    }

    /// The board's configuration version picks the DC volt 100 mV and 1 V rows: T528EC's at 0, T52954's
    /// otherwise - R20 (the comparator's input) and R23 bit 2 (AD1RLBUF) differ, as `SYSTem:CFGVER` switches them on
    /// the stock. The 10 V range has one row.
    #[test]
    fn the_config_version_picks_the_low_dc_volt_rows() {
        let reg = |row: &[u8; 52], r: u8| (0..26).find(|i| row[2 * i] == r).map(|i| row[2 * i + 1]).unwrap();
        let rows = |range: u8, v1: bool| compute(&StockInput { flag96: v1, ..stock_input(0, range) }).unwrap().hy3131;
        for range in [0, 1] {
            let (v0, v1) = (rows(range, false), rows(range, true));
            assert_eq!((reg(&v0, 0x20), reg(&v0, 0x23)), (T528EC[range as usize][7], 0x88), "range {range}, version 0");
            assert_eq!((reg(&v1, 0x20), reg(&v1, 0x23)), (0x60, 0x8c), "range {range}, version 1");
            let differ: Vec<u8> = (0..26).filter(|i| v0[2 * i + 1] != v1[2 * i + 1]).map(|i| v0[2 * i]).collect();
            assert!(
                differ.iter().all(|r| [0x20, 0x23].contains(r)),
                "range {range}: only R20 and R23 differ, not {differ:x?}"
            );
        }
        assert_eq!(rows(2, false), rows(2, true));
    }

    /// The DC volt input: High takes the divider off (Q6) on 100 mV and 1 V only; no row changes.
    #[test]
    fn the_dc_volt_input_sets_the_low_ranges_only() {
        use super::super::frontend::{Config, DcvInput, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        let row = |function, range, dcv_input| {
            row_for(&Config {
                function,
                range,
                rate: WireRate::Medium,
                sensor: SensorType::TcK,
                chop: true,
                dcv_input,
                power_sense: false,
            })
            .unwrap()
        };
        let dcv = WireFunction::Dcv;
        for range in [0, 1] {
            let (divider, high) = (row(dcv, range, DcvInput::Divider), row(dcv, range, DcvInput::High));
            assert_eq!(high.hy3131, divider.hy3131, "range {range}: the row stays");
            assert_eq!((divider.m595, high.m595), (0x03, 0x43), "range {range}: the stock's 0x43");
        }
        for range in [2, 3, 4] {
            assert_eq!(
                row(dcv, range, DcvInput::High),
                row(dcv, range, DcvInput::Divider),
                "range {range}: the divider stays"
            );
        }
        assert_eq!(
            row(WireFunction::Acv, 0, DcvInput::High),
            row(WireFunction::Acv, 0, DcvInput::Divider),
            "DC volts only"
        );
    }

    /// The 100 mV range turns the comparator on over OP1's output, both thresholds at their ends; no other range
    /// touches it.
    #[test]
    fn the_100mv_range_watches_its_amplifier() {
        use super::super::frontend::{Config, DcvInput, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        let reg = |s: &StockConfig, r: u8| (0..26).find(|i| s.hy3131[2 * i] == r).map(|i| s.hy3131[2 * i + 1]).unwrap();
        let row = |function, range| {
            row_for(&Config {
                function,
                range,
                rate: WireRate::Medium,
                sensor: SensorType::TcK,
                chop: true,
                dcv_input: DcvInput::Divider,
                power_sense: false,
            })
            .unwrap()
        };
        let mv = row(WireFunction::Dcv, 0);
        assert_eq!((reg(&mv, 0x20), reg(&mv, 0x21)), (CMP_ON_OP1O, 0x00));
        for (function, range) in
            [(WireFunction::Dcv, 1), (WireFunction::Dcv, 2), (WireFunction::Acv, 0), (WireFunction::Ohm2, 0)]
        {
            assert_ne!(reg(&row(function, range), 0x20), CMP_ON_OP1O, "{function:?} {range}");
        }
    }

    /// AC volts, AC current and the counters keep AD2's peaks (the peak hold on its samples), the RMS converter and its
    /// filter as the stock's rows have them; nothing else has the peak hold.
    #[test]
    fn the_ac_functions_hold_their_peaks() {
        use super::super::frontend::{Config, DcvInput, WireFunction, WireRate};
        use super::super::sensor::SensorType;
        let reg = |s: &StockConfig, r: u8| (0..26).find(|i| s.hy3131[2 * i] == r).map(|i| s.hy3131[2 * i + 1]).unwrap();
        let row = |function, range| {
            row_for(&Config {
                function,
                range,
                rate: WireRate::Medium,
                sensor: SensorType::TcK,
                chop: true,
                dcv_input: DcvInput::Divider,
                power_sense: false,
            })
            .unwrap()
        };
        for range in 0..=4 {
            assert_eq!(reg(&row(WireFunction::Acv, range), 0x29), 0xf0 | ENPKH, "range {range}");
        }
        // the counters look at their input the same way, and watch PB<4> 20 mV either side of 0 V, 60 mV on 100 V
        for f in [WireFunction::Freq, WireFunction::Period] {
            let rows = [0, 1, 2, 3, 4].map(|range| row(f, range));
            assert_eq!(rows.each_ref().map(|r| reg(r, 0x29)), [0xf0 | ENPKH; 5]);
            assert_eq!(rows.each_ref().map(|r| reg(r, 0x20) & 0xf0), [0xf0; 5]);
            assert_eq!(rows.each_ref().map(|r| reg(r, 0x21)), [0xdd, 0xdd, 0xdd, 0xbb, 0xdd]);
        }
        for range in 0..=6 {
            assert_ne!(reg(&row(WireFunction::Aci, range), 0x29) & ENPKH, 0, "AC current's, range {range}");
        }
        assert_eq!(reg(&row(WireFunction::Dcv, 0), 0x29) & ENPKH, 0);
    }

    /// Every range of a function has its row, and a range past its last one none: the next bytes in the stock's memory
    /// are another function's. Continuity and diode have one row each, and a thermocouple DC volts' 100 mV one.
    #[test]
    fn a_range_past_a_function_s_last_has_no_row() {
        use super::super::frontend::{Config, WireFunction, WireRate};
        use super::super::{range::range_count, sensor::SensorType};
        for function in WireFunction::ALL {
            let own = range_count(function);
            for range in 0..=12 {
                let cfg = Config {
                    function,
                    range,
                    rate: WireRate::Medium,
                    sensor: SensorType::TcK,
                    chop: true,
                    dcv_input: Default::default(),
                    power_sense: false,
                };
                let row = row_for(&cfg);
                if own > 0 {
                    assert_eq!(row.is_ok(), (range as usize) < own, "{function:?} {range}");
                } else if range == 0 {
                    assert!(row.is_ok(), "{function:?}");
                }
            }
        }
        let (tc, mv) = (WireFunction::Sensor as u8, WireFunction::Dcv as u8);
        assert_eq!(compute(&stock_input(tc, 0)), compute(&stock_input(mv, 0)));
    }

    /// The 595 map of docs/dm858-595-map.md: the observed stock bytes, but for the current ranges the map says.
    #[test]
    fn the_595_bytes_match_the_observed_stock_bytes() {
        let m595 = |func: u8, range: u8| compute(&stock_input(func, range)).unwrap().m595;
        assert_eq!(m595(0, 0), 0x03); // DCV 100 mV: Q1, Q0
        assert_eq!(m595(0, 1), 0x03); // DCV 1 V
        assert_eq!(m595(0, 2), 0x07); // DCV 10 V: Q2, Q1, Q0
        assert_eq!(m595(1, 0), 0x00); // ACV 100 mV
        assert_eq!(m595(1, 1), 0x04); // ACV 1 V: Q2
                                      // DC current: the stock's 1e 1e 2e 2e 06 06 without Q1 (the V jack)
        assert_eq!(m595(2, 0), 0x1c); // DCI 100 µA: Q4, Q3, Q2
        assert_eq!(m595(2, 1), 0x1c); // DCI 1 mA
        assert_eq!(m595(2, 2), 0x2c); // DCI 10 mA: Q5, Q3, Q2
        assert_eq!(m595(2, 3), 0x2c); // DCI 100 mA
        assert_eq!(m595(2, 4), 0x04); // DCI 1 A: Q2
        assert_eq!(m595(2, 5), 0x04); // DCI 10 A: 1 A's relays
        assert_eq!(m595(3, 0), 0x1e); // ACI: DC current's table with Q1
        assert_eq!(m595(3, 2), 0x2e);
        assert_eq!(m595(3, 0), 0x1e); // ACI 100 µA: the DCI shunt bytes (the same input path)
        assert_eq!(m595(3, 4), 0x06); // ACI 1 A
        assert_eq!(m595(3, 5), 0x06); // ACI 10 A
        assert_eq!(m595(4, 3), 0x02); // Ω 2WR 100 kΩ: Q1
        assert_eq!(m595(6, 0), 0x02); // CAP: Q1
        assert_eq!(m595(7, 0), 0x02); // CONT: Q1
        assert_eq!(m595(8, 0), 0x02); // DIODE: Q1
        assert_eq!(m595(10, 0), 0x00); // Freq 100 mV
        assert_eq!(m595(10, 1), 0x04); // Freq 1 V
    }
}
