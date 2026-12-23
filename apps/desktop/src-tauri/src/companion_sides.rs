//! Desktop Sides -> LAN companion (`docs/SIDES_INTEGRATION.md` §2).
//!
//! The main window builds a `CompanionSidesSync` from the live Sides state and hands it over
//! with `push_companion_sides` whenever the scene, script, current line or cues change. The
//! companion loop relays it to the HTTP server, and cues pinned on a tablet come back to the
//! desktop drawer as `companion-cues-pinned` events.

use std::collections::HashSet;
use std::sync::OnceLock;

use rr_control::{CompanionPinnedCue, CompanionSidesSync};
use tauri::{AppHandle, Emitter, State};

use crate::companion_bridge::SharedCompanionInfo;

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Remember the app handle so the companion loop can tell the UI about tablet cues.
pub fn install_app_handle(app: AppHandle) {
    let _ = APP.set(app);
}

pub fn app_handle() -> Option<AppHandle> {
    APP.get().cloned()
}

fn emit_tablet_cues(cues: &[CompanionPinnedCue]) {
    if let Some(app) = APP.get() {
        let _ = app.emit("companion-cues-pinned", cues);
    }
}

/// Keeps the server snapshot in step with the desktop and spots cues pinned on a tablet.
#[derive(Default)]
pub struct SidesRelay {
    pushed: Option<CompanionSidesSync>,
    /// Tablet cues the desktop hasn't echoed back yet; kept in every push until it does.
    pending: Vec<CompanionPinnedCue>,
}

impl SidesRelay {
    /// One loop step. Returns the snapshot to push (if it changed) and newly seen tablet cues.
    pub fn tick(
        &mut self,
        desktop: Option<CompanionSidesSync>,
        server: &CompanionSidesSync,
    ) -> (Option<CompanionSidesSync>, Vec<CompanionPinnedCue>) {
        let known: HashSet<&str> = self
            .pushed
            .iter()
            .flat_map(|p| p.cues.iter())
            .chain(self.pending.iter())
            .map(|c| c.id.as_str())
            .collect();
        let fresh: Vec<CompanionPinnedCue> = server
            .cues
            .iter()
            .filter(|c| !known.contains(c.id.as_str()))
            .cloned()
            .collect();
        self.pending.extend(fresh.iter().cloned());

        let Some(mut want) = desktop else {
            return (None, fresh);
        };
        self.pending
            .retain(|p| !want.cues.iter().any(|c| c.id == p.id));
        want.cues.extend(self.pending.iter().cloned());
        if self.pushed.as_ref() == Some(&want) {
            return (None, fresh);
        }
        self.pushed = Some(want.clone());
        (Some(want), fresh)
    }
}

/// One companion loop step: push desktop changes and report tablet cues to the UI.
pub fn relay_step(
    relay: &mut SidesRelay,
    desktop: Option<CompanionSidesSync>,
    server: &rr_control::HttpControlServer,
) {
    let (push, fresh) = relay.tick(desktop, &server.current_sides());
    if let Some(sides) = push {
        let _ = server.update_sides(sides);
    }
    if !fresh.is_empty() {
        emit_tablet_cues(&fresh);
    }
}

/// Latest Sides snapshot from the main window. Kept while the server is off, so turning the
/// companion on shows the current scene straight away.
#[tauri::command]
pub fn push_companion_sides(
    info: State<'_, SharedCompanionInfo>,
    sides: CompanionSidesSync,
) -> Result<(), String> {
    let slot = info
        .0
        .lock()
        .map(|g| g.sides_slot())
        .map_err(|_| "companion lock poisoned".to_owned())?;
    let mut guard = slot
        .lock()
        .map_err(|_| "companion sides lock poisoned".to_owned())?;
    *guard = Some(sides);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: &str, author: &str) -> CompanionPinnedCue {
        CompanionPinnedCue {
            id: id.into(),
            scene_number: "12".into(),
            element_id: "el-0002".into(),
            text: "door slam".into(),
            color: "#FFB000".into(),
            author: author.into(),
        }
    }

    fn desk(cues: Vec<CompanionPinnedCue>) -> CompanionSidesSync {
        CompanionSidesSync {
            scene_number: "12".into(),
            heading: "INT. FERRY DECK - NIGHT".into(),
            active_element_id: Some("el-0002".into()),
            cues,
            ..CompanionSidesSync::default()
        }
    }

    #[test]
    fn desktop_changes_are_pushed_once() {
        let mut relay = SidesRelay::default();
        let (push, fresh) = relay.tick(Some(desk(vec![])), &CompanionSidesSync::default());
        assert_eq!(push.map(|s| s.scene_number), Some("12".to_owned()));
        assert!(fresh.is_empty());
        let server = desk(vec![]);
        assert!(relay.tick(Some(desk(vec![])), &server).0.is_none());
        let mut moved = desk(vec![]);
        moved.active_element_id = Some("el-0003".into());
        assert!(relay.tick(Some(moved), &server).0.is_some());
    }

    #[test]
    fn tablet_cue_reaches_desktop_and_survives_until_acknowledged() {
        let mut relay = SidesRelay::default();
        let _ = relay.tick(Some(desk(vec![])), &CompanionSidesSync::default());
        let server = desk(vec![cue("cue-ipad", "Boom Op")]);

        // Seen once, reported once.
        let (push, fresh) = relay.tick(Some(desk(vec![])), &server);
        assert_eq!(fresh.len(), 1);
        // A desktop push before the UI has added it still carries the tablet cue.
        assert!(push.is_some_and(|s| s.cues.iter().any(|c| c.id == "cue-ipad")));
        let (_, again) = relay.tick(Some(desk(vec![])), &server);
        assert!(again.is_empty());

        // The drawer added it; deleting it on the desktop later really removes it.
        let _ = relay.tick(Some(desk(vec![cue("cue-ipad", "Boom Op")])), &server);
        let (push, fresh) = relay.tick(Some(desk(vec![])), &server);
        assert!(fresh.is_empty());
        assert!(push.is_some_and(|s| s.cues.is_empty()));
    }
}
