//! Compile-time and runtime SIMD capability reporting and dispatch helpers.
//!
//! Kernels across `veyveytool-*` follow a two-level strategy:
//! 1. **Compile time** (`#[cfg(target_feature = "...")]`): when built with
//!    `-C target-cpu=native` or explicit `-C target-feature=+avx512bw,...`, the
//!    highest compiled tier is invoked directly with zero runtime branch or
//!    CPUID overhead, and lower fallback code is dead-code-eliminated.
//! 2. **Runtime** (`is_x86_feature_detected!`): portable builds automatically
//!    pick the fastest tier supported by the host CPU (`AVX-512` → `AVX2+FMA` →
//!    `AVX2` → `SSE4.1`/`SSSE3` → `SSE2` → scalar).

use std::fmt;

/// Highest x86_64/general SIMD tier available.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SimdTier {
    Scalar,
    Sse2,
    Ssse3,
    Sse41,
    Avx2,
    Avx2Fma,
    Avx512,
}

impl SimdTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Sse2 => "sse2",
            Self::Ssse3 => "ssse3",
            Self::Sse41 => "sse4.1",
            Self::Avx2 => "avx2",
            Self::Avx2Fma => "avx2+fma",
            Self::Avx512 => "avx512",
        }
    }
}

impl fmt::Display for SimdTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Highest SIMD tier guaranteed at compile time by `-C target-cpu` / `-C target-feature`.
#[inline(always)]
pub const fn compiled_tier() -> SimdTier {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx512f",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    ))]
    {
        SimdTier::Avx512
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(all(
            target_feature = "avx512f",
            target_feature = "avx512bw",
            target_feature = "avx512vl"
        )),
        target_feature = "avx2",
        target_feature = "fma"
    ))]
    {
        SimdTier::Avx2Fma
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(all(
            target_feature = "avx512f",
            target_feature = "avx512bw",
            target_feature = "avx512vl"
        )),
        target_feature = "avx2",
        not(target_feature = "fma")
    ))]
    {
        SimdTier::Avx2
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(target_feature = "avx2"),
        target_feature = "sse4.1"
    ))]
    {
        SimdTier::Sse41
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(target_feature = "avx2"),
        not(target_feature = "sse4.1"),
        target_feature = "ssse3"
    ))]
    {
        SimdTier::Ssse3
    }
    #[cfg(all(
        target_arch = "x86_64",
        not(target_feature = "avx2"),
        not(target_feature = "sse4.1"),
        not(target_feature = "ssse3"),
        target_feature = "sse2"
    ))]
    {
        SimdTier::Sse2
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
    {
        SimdTier::Scalar
    }
}

/// Highest SIMD tier available on the current CPU (compile-time constant when
/// compiled for AVX-512, otherwise detected once via CPUID).
#[inline]
pub fn active_tier() -> SimdTier {
    #[cfg(target_arch = "x86_64")]
    {
        if compiled_tier() == SimdTier::Avx512 {
            return SimdTier::Avx512;
        }
        if is_x86_feature_detected!("avx512f")
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
        {
            return SimdTier::Avx512;
        }
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            return SimdTier::Avx2Fma;
        }
        if is_x86_feature_detected!("avx2") {
            return SimdTier::Avx2;
        }
        if is_x86_feature_detected!("sse4.1") {
            return SimdTier::Sse41;
        }
        if is_x86_feature_detected!("ssse3") {
            return SimdTier::Ssse3;
        }
        SimdTier::Sse2
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        SimdTier::Scalar
    }
}

/// Returns a concise human-readable summary of compiled vs. active SIMD features
/// (including crypto/bigint extensions like AVX-512IFMA, BMI2+ADX, and AES-NI).
pub fn feature_summary() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        let mut extras = Vec::new();
        if is_x86_feature_detected!("avx512ifma") && is_x86_feature_detected!("avx512vl") {
            extras.push("avx512ifma");
        }
        if is_x86_feature_detected!("bmi2") && is_x86_feature_detected!("adx") {
            extras.push("bmi2+adx");
        }
        if is_x86_feature_detected!("aes") {
            extras.push("aes-ni");
        }
        if extras.is_empty() {
            format!("compiled={} active={}", compiled_tier(), active_tier())
        } else {
            format!(
                "compiled={} active={} (+{})",
                compiled_tier(),
                active_tier(),
                extras.join(",")
            )
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        format!("compiled={} active={}", compiled_tier(), active_tier())
    }
}
