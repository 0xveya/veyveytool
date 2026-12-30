//! Multi-symbol arithmetic coder (MSAC) — zero-copy slice input, safe Rust
//! fallback with checked SIMD dispatch hooks.
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::ffi::{c_int, c_uint};
use std::mem;
use std::ops::Range;
use std::sync::Arc;

use super::compat::clz;
use super::compat::intops::{inv_recenter, ulog2};
use super::simd;

type EcWin = usize;
const EC_PROB_SHIFT: c_uint = 6;
const EC_MIN_PROB: c_uint = 4;
const EC_WIN_SIZE: usize = mem::size_of::<EcWin>() << 3;

#[derive(Clone, Default)]
pub struct MsacContext {
    data: Option<Arc<[u8]>>,
    pub(crate) start: usize,
    pub(crate) pos: usize,
    pub(crate) end: usize,
    pub(crate) dif: EcWin,
    pub(crate) rng: c_uint,
    pub(crate) cnt: c_int,
    pub(crate) allow_update_cdf: bool,
}

impl MsacContext {
    pub fn new(data: super::internal::CArc, disable_cdf_update: bool) -> Self {
        let mut s = Self::default();
        rav1d_msac_init(&mut s, data.buf, data.range, disable_cdf_update);
        s
    }

    #[inline(always)]
    pub fn allow_update_cdf(&self) -> bool {
        self.allow_update_cdf
    }

    #[inline(always)]
    pub fn buf_index(&self) -> usize {
        self.pos - self.start
    }

    #[inline(always)]
    pub fn data(&self) -> &[u8] {
        match &self.data {
            Some(buf) => &buf[self.start..self.end],
            None => &[],
        }
    }

    #[inline(always)]
    pub(crate) fn slice(&self) -> &[u8] {
        match &self.data {
            Some(buf) => &buf[self.pos..self.end],
            None => &[],
        }
    }
}

#[inline(always)]
pub(crate) fn ctx_refill(s: &mut MsacContext) {
    let mut c = (EC_WIN_SIZE as c_int) - 24 - s.cnt;
    let mut dif = s.dif;
    let data = match &s.data {
        Some(buf) => &buf[..s.end],
        None => &[],
    };
    let mut pos = s.pos;
    loop {
        if pos >= data.len() {
            dif |= !(!(0xff as EcWin) << c);
            break;
        }
        dif |= ((data[pos] ^ 0xff) as EcWin) << c;
        pos += 1;
        c -= 8;
        if c < 0 {
            break;
        }
    }
    s.pos = pos;
    s.dif = dif;
    s.cnt = (EC_WIN_SIZE as c_int) - 24 - c;
}

#[inline(always)]
pub(crate) fn ctx_norm(s: &mut MsacContext, dif: EcWin, rng: c_uint) {
    let d = 15 ^ (31 ^ clz(rng));
    let cnt = s.cnt;
    debug_assert!(rng <= 65535);
    s.dif = dif << d;
    s.rng = rng << d;
    s.cnt = cnt - d;
    if (cnt as u32) < (d as u32) {
        ctx_refill(s);
    }
}

pub fn rav1d_msac_init(
    s: &mut MsacContext,
    data: Arc<[u8]>,
    range: Range<usize>,
    disable_cdf_update_flag: bool,
) {
    s.start = range.start.min(data.len());
    s.pos = s.start;
    s.end = range.end.min(data.len()).max(s.start);
    s.data = Some(data);
    s.dif = 0;
    s.rng = 0x8000;
    s.cnt = -15;
    s.allow_update_cdf = !disable_cdf_update_flag;
    ctx_refill(s);
}

#[inline(always)]
pub fn rav1d_msac_decode_bool_equi(s: &mut MsacContext) -> bool {
    let r = s.rng;
    let mut dif = s.dif;
    let mut v = (r >> 8 << 7) + EC_MIN_PROB;
    let vw = (v as EcWin) << (EC_WIN_SIZE - 16);
    let ret = dif >= vw;
    dif = dif.wrapping_sub((ret as EcWin) * vw);
    v = v.wrapping_add((ret as c_uint).wrapping_mul(r.wrapping_sub(2 * v)));
    ctx_norm(s, dif, v);
    !ret
}

#[inline(always)]
pub fn rav1d_msac_decode_bool(s: &mut MsacContext, f: c_uint) -> bool {
    let r = s.rng;
    let mut dif = s.dif;
    let mut v = ((r >> 8) * (f >> EC_PROB_SHIFT) >> (7 - EC_PROB_SHIFT)) + EC_MIN_PROB;
    let vw = (v as EcWin) << (EC_WIN_SIZE - 16);
    let ret = dif >= vw;
    dif = dif.wrapping_sub((ret as EcWin) * vw);
    v = v.wrapping_add((ret as c_uint).wrapping_mul(r.wrapping_sub(2 * v)));
    ctx_norm(s, dif, v);
    !ret
}

#[inline(always)]
pub fn rav1d_msac_decode_bool_adapt(s: &mut MsacContext, cdf: &mut [u16; 2]) -> bool {
    let bit = rav1d_msac_decode_bool(s, cdf[0] as c_uint);
    if s.allow_update_cdf {
        let count = cdf[1];
        let rate = 4 + (count >> 4);
        if bit {
            cdf[0] += (1 << 15) - cdf[0] >> rate;
        } else {
            cdf[0] -= cdf[0] >> rate;
        }
        cdf[1] = count + (count < 32) as u16;
    }
    bit
}

#[inline]
pub fn rav1d_msac_decode_bools(s: &mut MsacContext, n: u8) -> c_uint {
    let mut v = 0;
    for _ in 0..n {
        v = v << 1 | rav1d_msac_decode_bool_equi(s) as c_uint;
    }
    v
}

#[inline]
pub fn rav1d_msac_decode_uniform(s: &mut MsacContext, n: c_uint) -> c_int {
    assert!(n > 0);
    let l = ulog2(n) as u8 + 1;
    assert!(l > 1);
    let m = (1 << l) - n;
    let v = rav1d_msac_decode_bools(s, l - 1);
    (if v < m {
        v
    } else {
        (v << 1) - m + rav1d_msac_decode_bool_equi(s) as c_uint
    }) as c_int
}

pub fn rav1d_msac_decode_subexp(s: &mut MsacContext, r#ref: c_uint, n: c_uint, mut k: u8) -> c_int {
    assert!(n >> k == 8);
    let mut a = 0;
    if rav1d_msac_decode_bool_equi(s) {
        if rav1d_msac_decode_bool_equi(s) {
            k += rav1d_msac_decode_bool_equi(s) as u8 + 1;
        }
        a = 1 << k;
    }
    let v = rav1d_msac_decode_bools(s, k) + a;
    (if r#ref * 2 <= n {
        inv_recenter(r#ref, v)
    } else {
        n - 1 - inv_recenter(n - 1 - r#ref, v)
    }) as c_int
}

#[inline(always)]
pub(crate) fn msac_decode_symbol_adapt_scalar(
    s: &mut MsacContext,
    cdf: &mut [u16],
    n_symbols: u8,
) -> u8 {
    let c = (s.dif >> (EC_WIN_SIZE - 16)) as c_uint;
    let r = s.rng >> 8;
    let mut u;
    let mut v = s.rng;
    let mut val = 0;
    debug_assert!(n_symbols < 16);
    debug_assert!(cdf[n_symbols as usize] <= 32);
    loop {
        u = v;
        v = r * ((cdf[val as usize] >> EC_PROB_SHIFT) as c_uint);
        v >>= 7 - EC_PROB_SHIFT;
        v += EC_MIN_PROB * ((n_symbols as c_uint) - val);
        if c >= v {
            break;
        }
        val += 1;
    }
    ctx_norm(
        s,
        s.dif.wrapping_sub((v as EcWin) << (EC_WIN_SIZE - 16)),
        u - v,
    );
    if s.allow_update_cdf {
        let count = cdf[n_symbols as usize];
        let rate = 4 + (count >> 4) + (n_symbols > 2) as u16;
        let val = val as usize;
        for c in &mut cdf[..val] {
            *c += ((1 << 15) - *c) >> rate;
        }
        for c in &mut cdf[val..n_symbols as usize] {
            *c -= *c >> rate;
        }
        cdf[n_symbols as usize] = count + (count < 32) as u16;
    }
    val as u8
}

#[inline(always)]
pub fn rav1d_msac_decode_symbol_adapt4(s: &mut MsacContext, cdf: &mut [u16], n_symbols: u8) -> u8 {
    simd::msac_decode_symbol_adapt4(s, cdf, n_symbols)
}

#[inline(always)]
pub fn rav1d_msac_decode_symbol_adapt8(s: &mut MsacContext, cdf: &mut [u16], n_symbols: u8) -> u8 {
    simd::msac_decode_symbol_adapt8(s, cdf, n_symbols)
}

#[inline(always)]
pub fn rav1d_msac_decode_symbol_adapt16(s: &mut MsacContext, cdf: &mut [u16], n_symbols: u8) -> u8 {
    simd::msac_decode_symbol_adapt16(s, cdf, n_symbols)
}

#[inline(always)]
pub fn rav1d_msac_decode_hi_tok(s: &mut MsacContext, cdf: &mut [u16; 4]) -> u8 {
    let mut tok_br = rav1d_msac_decode_symbol_adapt4(s, cdf, 3);
    let mut tok = 3 + tok_br;
    if tok_br == 3 {
        tok_br = rav1d_msac_decode_symbol_adapt4(s, cdf, 3);
        tok = 6 + tok_br;
        if tok_br == 3 {
            tok_br = rav1d_msac_decode_symbol_adapt4(s, cdf, 3);
            tok = 9 + tok_br;
            if tok_br == 3 {
                tok = 12 + rav1d_msac_decode_symbol_adapt4(s, cdf, 3);
            }
        }
    }
    tok
}
