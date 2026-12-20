//! Default cart tracks, drives, and initial takes for Virtual Test Signal startup.

use crate::types::{DriveDto, MonitorDto, TakeDto, TrackDto};

pub const DEFAULT_TRACK_COUNT: usize = 16;

pub fn build_default_drives() -> Vec<DriveDto> {
    vec![
        DriveDto {
            id: "primary".into(),
            role: "PRIMARY".into(),
            label: "PROD_NVME_A".into(),
            path: "D:\\Resonate_Rolls".into(),
            volume_guid: "\\\\?\\Volume{a100-4800-9000-0001}\\".into(),
            free_gb: 1420.0,
            remaining_hhmm: "68:20".into(),
            status: "OK".into(),
            queue_pct: 2,
            verified_count: 3,
        },
        DriveDto {
            id: "backup".into(),
            role: "BACKUP".into(),
            label: "DIT_SD_B".into(),
            path: "E:\\Resonate_Mirror".into(),
            volume_guid: "\\\\?\\Volume{b200-4800-9000-0002}\\".into(),
            free_gb: 242.5,
            remaining_hhmm: "11:40".into(),
            status: "OK".into(),
            queue_pct: 3,
            verified_count: 3,
        },
    ]
}

pub fn build_default_monitor() -> MonitorDto {
    MonitorDto {
        output_mode: "DEDICATED_OUT".into(),
        source: "MIX_LR".into(),
        solo_mode: "EXCLUSIVE".into(),
        dim: false,
        slate_active: false,
        private_line_active: false,
        print_slate_to_isos: false,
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
        ("LAV 1 — MAYA", "ISO", "lav", true, false, false),
        ("LAV 2 — COLE", "ISO", "lav", true, false, false),
        ("LAV 3 — DR. LIN", "ISO", "lav", true, false, false),
        ("LAV 4 — AGENT", "ISO", "lav", true, false, false),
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
            let (name, role, group, armed, linked, ltc) =
                presets
                    .get(i)
                    .copied()
                    .unwrap_or(("ISO TRACK", "ISO", "lav", false, false, false));
            TrackDto {
                index: i,
                number: i + 1,
                name: name.into(),
                role: role.into(),
                color_group: group.into(),
                armed,
                solo: false,
                pfl: false,
                mute: ltc,
                stereo_linked_next: linked,
                gain_db: 0.0,
                pan: if i % 2 == 0 && linked { -1.0 } else { 0.0 },
                dugan_mode: if role == "ISO" && group == "lav" {
                    "AUTO".into()
                } else {
                    "OFF".into()
                },
                dugan_weight_db: 0.0,
                dugan_gr_db: 0.0,
                input_source: Some(i),
                ltc_channel: ltc,
            }
        })
        .collect()
}

pub fn build_seed_takes() -> Vec<TakeDto> {
    vec![
        TakeDto {
            id: "tk-0003".into(),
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
            notes: "Clean boom; slight AC hum at tail".into(),
            filename: "12A_T03.WAV".into(),
            file_path: None,
            verified: true,
            track_names: vec![
                "MIX L".into(),
                "MIX R".into(),
                "BOOM 1".into(),
                "LAV 1 — MAYA".into(),
            ],
        },
        TakeDto {
            id: "tk-0002".into(),
            scene: "12A".into(),
            take: 2,
            roll: "S001".into(),
            tc_start: "01:18:40:12".into(),
            duration_secs: 28.0,
            duration_tc: "00:00:28".into(),
            track_count: 8,
            circled: false,
            wild_track: false,
            false_take: true,
            notes: "Plane overhead — False start".into(),
            filename: "12A_T02.WAV".into(),
            file_path: None,
            verified: true,
            track_names: vec![
                "MIX L".into(),
                "MIX R".into(),
                "BOOM 1".into(),
                "LAV 1 — MAYA".into(),
            ],
        },
        TakeDto {
            id: "tk-0001".into(),
            scene: "12A".into(),
            take: 1,
            roll: "S001".into(),
            tc_start: "01:14:02:00".into(),
            duration_secs: 64.0,
            duration_tc: "00:01:04".into(),
            track_count: 8,
            circled: false,
            wild_track: true,
            false_take: false,
            notes: "Room tone — Stage A quiet".into(),
            filename: "12A_WILD_T01.WAV".into(),
            file_path: None,
            verified: true,
            track_names: vec![
                "MIX L".into(),
                "MIX R".into(),
                "BOOM 1".into(),
                "BOOM 2".into(),
            ],
        },
    ]
}
