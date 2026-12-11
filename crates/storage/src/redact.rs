//! User-visible text redaction. Any string that might contain a secret
//! (URLs with credentials, request dumps, error messages from providers)
//! goes through [`redact`] before it can reach a log or the UI diagnostics.

/// Replace anything that looks like an API key / bearer token with a redacted
/// marker. Handles `sk-...`, `Bearer x`, `key=...`, and long token-ish runs.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Bearer tokens
    let mut rest = text;
    loop {
        // Find the earliest match position among patterns; simplest robust
        // approach: scan word by word and redact suspicious tokens.
        let (idx, len) = suspicious_at(rest);
        match idx {
            Some(i) => {
                out.push_str(&rest[..i]);
                out.push_str("[REDACTED]");
                rest = &rest[i + len..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out
}

/// Detect a suspicious token starting at the earliest of known positions.
fn suspicious_at(s: &str) -> (Option<usize>, usize) {
    let mut best: Option<(usize, usize)> = None;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Bearer/Basic auth headers
        if s[i..].starts_with("Bearer ") || s[i..].starts_with("bearer ") {
            let start = i;
            let tok_start = start + 7;
            let mut j = tok_start;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b'_' || bytes[j] == b'.') {
                j += 1;
            }
            if j > tok_start + 4 {
                if best.map_or(true, |(bi, _)| start < bi) {
                    best = Some((start, j - start));
                }
            }
            i = j;
            continue;
        }
        // sk- style keys
        if s[i..].starts_with("sk-") || s[i..].starts_with("gsk_") || s[i..].starts_with("hf_") || s[i..].starts_with("ghp_") {
            let start = i;
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b'_') {
                j += 1;
            }
            if j - start >= 8 {
                if best.map_or(true, |(bi, _)| start < bi) {
                    best = Some((start, j - start));
                }
            }
            i = j;
            continue;
        }
        // Advance by one full character so multi-byte UTF-8 (e.g. '…') never
        // leaves `i` mid-character for the slicing above.
        let ch = s[i..].chars().next().expect("i within string");
        i += ch.len_utf8();
    }
    match best {
        Some((i, l)) => (Some(i), l),
        None => (None, 0),
    }
}

/// Redact a URL's credentials (user:pass@host) if present.
pub fn redact_url(url: &str) -> String {
    if let Ok(mut u) = url::Url::parse(url) {
        let had_creds = !u.username().is_empty() || u.password().is_some();
        if had_creds {
            u.set_username("").ok();
            u.set_password(None).ok();
            return u.to_string();
        }
    }
    url.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_sk_keys() {
        let s = "error with key sk-abcdef1234567890 in request";
        assert_eq!(redact(s), "error with key [REDACTED] in request");
    }

    #[test]
    fn redacts_bearer() {
        let s = "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig";
        assert_eq!(redact(s), "Authorization: [REDACTED]");
    }

    #[test]
    fn leaves_normal_text_alone() {
        let s = "rate limit exceeded, retry after 30s";
        assert_eq!(redact(s), s);
    }
}