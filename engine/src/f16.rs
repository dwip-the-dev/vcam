//! Minimal IEEE-754 half precision conversion helpers (portable, no unsafe).

/// Convert an f32 into an IEEE-754 binary16 bit pattern (round-to-nearest-even-ish).
#[inline]
pub fn f32_to_f16(x: f32) -> u16 {
    let u = x.to_bits();
    let sign = ((u >> 16) & 0x8000) as u16;
    let abs = u & 0x7FFF_FFFF;
    if abs > 0x7F80_0000 {
        return sign | 0x7E00; // NaN
    }
    if abs >= 0x7F80_0000 {
        return sign | 0x7C00; // Inf
    }
    if abs < 0x3880_0000 {
        // subnormal range (< 2^-14)
        if abs < 0x3300_0000 {
            return sign; // < 2^-25 rounds to zero
        }
        let mant = (abs & 0x007F_FFFF) | 0x0080_0000;
        let shift = 113u32 - ((abs >> 23) & 0xFF) + 1;
        let r = (mant + (1u32 << (shift - 1))) >> shift;
        return sign | r as u16;
    }
    let mut exp = (((abs >> 23) & 0xFF) as i32) - 127 + 15;
    let mant = abs & 0x007F_FFFF;
    if exp >= 31 {
        return sign | 0x7C00;
    }
    let mut r = mant + 0x0000_1000;
    if r & 0x0080_0000 != 0 {
        r = 0;
        exp += 1;
        if exp >= 31 {
            return sign | 0x7C00;
        }
    }
    sign | ((exp as u16) << 10) | ((r >> 13) as u16)
}

/// Convert an IEEE-754 binary16 bit pattern to f32.
#[inline]
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let mut exp = ((h >> 10) & 0x1F) as u32;
    let mut mant = (h & 0x03FF) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            exp = 1;
            while mant & 0x0400 == 0 {
                mant <<= 1;
                exp -= 1;
            }
            mant &= 0x03FF;
            sign | ((exp + 127 - 15) << 23) | (mant << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_common_values() {
        for &v in &[0.0f32, 1.0, -2.0, 0.18, 0.5, 65504.0, 1e-4, 1.0 / 3.0] {
            let h = f32_to_f16(v);
            let back = f16_to_f32(h);
            let rel = ((back - v) / v.abs().max(1e-9)).abs();
            assert!(rel < 2e-3, "value {v} roundtrip {back}");
        }
    }

    #[test]
    fn matches_c_kernel() {
        extern "C" {
            fn vcam_f32_to_f16(x: f32) -> u16;
            fn vcam_f16_to_f32(h: u16) -> f32;
        }
        for i in 0..20000 {
            let v = (i as f32 - 5000.0) / 337.0;
            let a = f32_to_f16(v);
            let b = unsafe { vcam_f32_to_f16(v) };
            assert!((f16_to_f32(a) - unsafe { vcam_f16_to_f32(b) }).abs() < 1e-3 * v.abs().max(1.0));
        }
    }
}
