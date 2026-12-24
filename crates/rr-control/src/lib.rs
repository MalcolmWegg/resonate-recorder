//! `rr-control` — External control surface & ecosystem layer:
//! HTTP/1.1 REST + RFC 6455 WebSocket Stream Deck API & LAN Web Companion (6-digit PIN/QR,
//! `127.0.0.1` default), OSC 1.0 server/client, Mixing Station universal console bridge (Q61),
//! 5 wireless RF receiver telemetry plugins (Q41), MIDI MMC + bidirectional Mackie Control (Q45) +
//! MTC passthrough + MIDI Learn, GPIO/RS-232 contact closure (Q43), 3-pedal USB HID foot switch
//! (Q44), and global hotkeys with Q26 typing-focus safety.

pub mod auth;
pub mod command;
pub mod error;
pub mod gpio_serial;
pub mod hotkeys;
pub mod http_api;
mod http_routes;
pub mod midi;
pub mod mixing_station;
pub mod osc;
pub mod rf_telemetry;
pub mod sides_companion;
pub mod web_companion;
pub mod ws;

pub use auth::{
    validate_safe_route_path, BindMode, CompanionAuth, CompanionRole, DEFAULT_HTTP_PORT,
    DEFAULT_OSC_PORT, PIN_FAILURES_BEFORE_LOCKOUT, PIN_FAILURES_OF_ALL,
};
pub use command::{ControlAction, ControlEvent, ControlSource, ControlStatus, MetadataPatch};
pub use error::{ControlError, Result};
pub use gpio_serial::{
    encode_tally_frame, parse_serial_command_line, GpioController, GpioPin, GpioPinBinding,
    GpioTriggerMode, PinPolarity,
};
pub use hotkeys::{
    ControlProfile, FootPedalDecoder, FootPedalMap, HotkeyBackend, HotkeyChord, HotkeyMap, KeyCode,
    KeyModifiers, MockHotkeyBackend, PedalBinding, PedalSlot,
};
pub use http_api::{HttpControlServer, HttpServerConfig};
pub use midi::{
    decode_mmc_sysex, encode_mackie_feedback, encode_mmc_sysex, parse_midi_bytes,
    MackieSurfaceFeedback, MidiBindingKey, MidiMessage, MidiRouter, MidiRoutingResult, MmcCommand,
};
pub use mixing_station::{
    encode_channel_mute_osc, encode_comms_mute_group_osc, encode_phantom_48v_osc,
    encode_preamp_gain_osc, parse_mixing_station_osc, parse_mixing_station_rest_channels,
    sync_channel_names_and_colors, ChannelSyncDiff, ConsoleChannelInfo, ConsoleUserButtonMap,
    LocalTrackSlot, NameSyncPolicy,
};
pub use osc::{
    build_status_osc_messages, decode_osc_packet, encode_osc_message, osc_message_to_action,
    OscArg, OscClient, OscControlServer, OscMessage,
};
pub use rf_telemetry::{
    LectrosonicsPlugin, RfBrand, RfChannelTelemetry, RfReceiverPlugin, RfTelemetryRegistry,
    SennheiserEwDxPlugin, ShureAxientPlugin, SoundDevicesA20Plugin, WisycomPlugin,
    LOW_BATTERY_THRESHOLD_PCT, RF_DROPOUT_THRESHOLD_DBM,
};
pub use sides_companion::{
    CompanionPinnedCue, CompanionSidesLine, CompanionSidesSync, PinCueRequest,
};
pub use web_companion::COMPANION_HTML;
pub use ws::{
    compute_ws_accept_key, read_ws_frame, write_ws_client_frame, write_ws_server_frame, WsFrame,
};

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-control"
}
