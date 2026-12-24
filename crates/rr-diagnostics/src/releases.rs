//! Which published build is the newest, and is it this one?
//!
//! Every build so far is published as a pre-release, and the builds between two versions all
//! carry the same version number. So the whole list is read, the newest is told by the time
//! it was published, and a build knows itself by the name it was published under.

use crate::error::{DiagnosticsError, Result};
use crate::semver::parse_semver;
use crate::updater::{parse_release_value, ReleaseInfo, UpdateCheckResult};

/// The published releases, newest first. Drafts and releases with unknown names are left out.
/// A single release (a studio's own `latest.json`) counts as a list of one.
pub fn parse_release_list(raw: &str) -> Result<Vec<ReleaseInfo>> {
    let v: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| DiagnosticsError::InvalidConfig(format!("invalid release json: {e}")))?;
    let Some(items) = v.as_array() else {
        return Ok(vec![parse_release_value(&v)?]);
    };
    let mut list: Vec<ReleaseInfo> = items
        .iter()
        .filter(|r| r.get("draft").and_then(serde_json::Value::as_bool) != Some(true))
        .filter_map(|r| parse_release_value(r).ok())
        .collect();
    // ISO 8601 times in UTC: the order of the text is the order in time.
    list.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    Ok(list)
}

/// `build` is the name this copy was published under, when it knows it.
pub fn compare_with_newest(
    current_version: &str,
    build: Option<&str>,
    mut list: Vec<ReleaseInfo>,
) -> Result<UpdateCheckResult> {
    if list.is_empty() {
        return Err(DiagnosticsError::InvalidConfig(
            "no release has been published yet".to_owned(),
        ));
    }
    let own = build.map_or_else(|| format!("v{current_version}"), ToOwned::to_owned);
    let newest = list.remove(0);
    let current = parse_semver(current_version)?;
    let latest = parse_semver(&newest.version)?;
    let core = |v: &crate::semver::SemVer| (v.major, v.minor, v.patch);
    // A copy that was never published is judged by its version alone.
    let published = newest.tag_name == own || list.iter().any(|r| r.tag_name == own);
    let up_to_date = newest.tag_name == own || (!published && core(&current) > core(&latest));
    Ok(if up_to_date {
        UpdateCheckResult::UpToDate {
            current_version: own,
            latest_version: newest.version,
        }
    } else {
        UpdateCheckResult::UpdateAvailable {
            current_version: own,
            release: newest,
        }
    })
}
