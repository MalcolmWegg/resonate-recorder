//! Default cart tracks and monitor settings.

#[cfg(test)]
use crate::cart::types::TakeDto;
use crate::cart::types::{MonitorDto, TrackDto};

pub const DEFAULT_TRACK_COUNT: usize = 16;
/// Index of the track that can listen to timecode.
pub const TIMECODE_TRACK: usize = 15;

/// What a track is called that nobody has named.
pub fn plain_name(index: usize) -> String {
    format!("TRACK {}", index + 1)
}

pub fn build_default_monitor() -> MonitorDto {
    MonitorDto {
        output_mode: "DEDICATED_OUT".into(),
        source: "MIX_LR".into(),
        solo_mode: "EXCLUSIVE".into(),
        dim: false,
        slate_active: false,
        private_line_active: false,
        mix_limiter_enabled: true,
        meter_tap: "PRE_FADER".into(),
        level_pct: 78,
    }
}

pub fn build_default_tracks(count: usize) -> Vec<TrackDto> {
    let presets = [
        ("MIX L", "MIX", "mix", true, true, false),
        ("MIX R", "MIX", "mix", true, false, false),
        ("BOOM 1", "ISO", "boom", true, false, false),
        ("BOOM 2", "ISO", "boom", true, false, false),
        ("LAV 1", "ISO", "lav", true, false, false),
        ("LAV 2", "ISO", "lav", true, false, false),
        ("LAV 3", "ISO", "lav", true, false, false),
        ("LAV 4", "ISO", "lav", true, false, false),
        ("PLANT CAR L", "ISO", "plant", false, true, false),
        ("PLANT CAR R", "ISO", "plant", false, false, false),
        ("AMB ST L", "ISO", "amb", false, true, false),
        ("AMB ST R", "ISO", "amb", false, false, false),
        ("PLAYBACK L", "ISO", "playback", false, true, false),
        ("PLAYBACK R", "ISO", "playback", false, false, false),
        ("AUX SPARE", "ISO", "aux", false, false, false),
        ("LTC IN (EXCL)", "AUX", "ltc", false, false, true),
    ];

    (0..count)
        .map(|i| {
            let (name, role, group, armed, linked, ltc) = presets
                .get(i)
                .copied()
                .unwrap_or(("", "ISO", "lav", false, false, false));
            TrackDto {
                index: i,
                number: i + 1,
                name: if name.is_empty() {
                    plain_name(i)
                } else {
                    name.into()
                },
                role: role.into(),
                color_group: group.into(),
                armed,
                solo: false,
                pfl: false,
                mute: ltc,
                stereo_linked_next: linked,
                gain_db: 0.0,
                hpf_hz: 0.0,
                phase_invert: false,
                pan: if i % 2 == 0 && linked { -1.0 } else { 0.0 },
                dugan_mode: "OFF".into(),
                dugan_weight_db: 0.0,
                dugan_gr_db: 0.0,
                input_source: Some(i),
                ltc_channel: ltc,
                slate: false,
            }
        })
        .collect()
}

/// Test-only take fixture (never shown to users).
#[cfg(test)]
pub fn test_take() -> TakeDto {
    TakeDto {
        id: "tk-test".into(),
        scene: "12A".into(),
        take: 3,
        roll: "S001".into(),
        tc_start: "01:21:14:08".into(),
        duration_secs: 142.5,
        duration_tc: "00:02:22".into(),
        track_count: 8,
        circled: true,
        wild_track: false,
        false_take: false,
        notes: "fixture".into(),
        filename: "12A_T03.WAV".into(),
        file_path: None,
        verified: true,
        track_names: vec!["MIX L".into(), "MIX R".into()],
        sample_rate: Some(48_000),
        sha256: None,
        mirror_verified: None,
        backup_path: None,
        edit_owed: false,
        moving: None,
        new_name: None,
    }
}
