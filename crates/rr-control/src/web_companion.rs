//! Self-contained LAN Web Companion for tablets and phones (`docs/MIXER_JUDGMENT.md` §6,
//! `docs/SIDES_INTEGRATION.md` §2). No CDN: the page, manifest and icon are compiled in.
//!
//! - Read-only monitor for Boom Op / Script Supervisor: sticky timecode / REC / scene / take
//!   header, screenplay sides in large type with lav-track colours, dual dialogue, auto-scroll
//!   to the active line, next-speaker highlight and pinned cues.
//! - PIN-protected Mixer Mode (6-digit PIN unlock -> REC / STOP / slate / PL).
//!
//! The page builds every script element with `createElement` / `textContent` and only uses
//! `#RGB` / `#RRGGBB` colours, so text from an imported PDF can never become markup.

/// The companion page (`GET /` and `GET /companion`).
pub const COMPANION_HTML: &str = include_str!("companion/index.html");

/// Web App Manifest, so Add to Home Screen opens the page full screen.
pub const COMPANION_MANIFEST: &str = include_str!("companion/manifest.webmanifest");

/// Home-screen / Apple touch icon.
pub const COMPANION_ICON_PNG: &[u8] = include_bytes!("companion/icon-256.png");

/// Static companion assets served without authentication (they hold no live data).
pub fn companion_asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    match path {
        "/" | "/companion" => Some(("text/html; charset=utf-8", COMPANION_HTML.as_bytes())),
        "/manifest.webmanifest" => {
            Some(("application/manifest+json", COMPANION_MANIFEST.as_bytes()))
        }
        "/icon-256.png" | "/apple-touch-icon.png" => Some(("image/png", COMPANION_ICON_PNG)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_never_builds_markup_from_strings() {
        assert!(!COMPANION_HTML.contains("innerHTML"));
        assert!(!COMPANION_HTML.contains("outerHTML"));
        assert!(!COMPANION_HTML.contains("insertAdjacentHTML"));
        assert!(!COMPANION_HTML.contains("document.write"));
        assert!(!COMPANION_HTML.contains("http://") && !COMPANION_HTML.contains("https://"));
    }

    #[test]
    fn manifest_is_valid_json_and_assets_resolve() {
        let v: serde_json::Value = serde_json::from_str(COMPANION_MANIFEST).unwrap_or_default();
        assert_eq!(v["display"], "standalone");
        assert!(companion_asset("/manifest.webmanifest").is_some());
        assert!(companion_asset("/icon-256.png").is_some_and(|(_, b)| b.starts_with(b"\x89PNG")));
        assert!(companion_asset("/etc/passwd").is_none());
    }
}
