//! Design tokens for the Free-LLM desktop app.
//!
//! One place for every color so the UI stays coherent and themeable.
//! Dark-first: free-LLM is a tool for long sessions.

use gpui::Rgba;

/// Const-friendly hex -> opaque [`Rgba`]. `gpui::rgb` is not `const`, but the
/// fields are public, so we build the value directly.
const fn hex(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub const BG: Rgba = hex(0x111318);
pub const BG_ELEVATED: Rgba = hex(0x181b22);
pub const BG_HOVER: Rgba = hex(0x1f232d);
pub const BORDER: Rgba = hex(0x262a35);
pub const TEXT: Rgba = hex(0xe6e8ee);
pub const TEXT_MUTED: Rgba = hex(0x8b90a0);
pub const ACCENT: Rgba = hex(0x6d8cff);
pub const SUCCESS: Rgba = hex(0x4cc38a);
pub const WARNING: Rgba = hex(0xe5b95e);
pub const DANGER: Rgba = hex(0xe5655e);
pub const INPUT_BG: Rgba = hex(0x14171d);

/// Fully transparent surface, used as the "no highlight" background so the
/// `if selected { .. } else { .. }` branches stay the same type.
pub const TRANSPARENT: Rgba = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

/// Free-tier badge color per classification. Strict honesty: trial credits
/// get a different (warning) color than truly free, and expired/unknown get
/// danger/muted colors.
pub fn free_tier_color(tier: free_llm_catalog::FreeTier) -> Rgba {
    match tier {
        free_llm_catalog::FreeTier::TrulyFree => SUCCESS,
        free_llm_catalog::FreeTier::TrialCredits => WARNING,
        free_llm_catalog::FreeTier::Expired => DANGER,
        free_llm_catalog::FreeTier::Unknown => TEXT_MUTED,
    }
}


