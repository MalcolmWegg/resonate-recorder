//! `rr-control` — External control surface & ecosystem layer:
//! HTTP/1.1 REST + RFC 6455 WebSocket Stream Deck API & LAN Web Companion (6-digit PIN/QR,
//! `127.0.0.1` default), OSC 1.0 server/client, what a console tells by way of Mixing Station (Q61),
//! radio mic receivers of Shure and Sennheiser (Q41), MIDI MMC + bidirectional Mackie Control (Q45) +
//! MTC passthrough + MIDI Learn, GPIO/RS-232 contact closure (Q43), 3-pedal USB HID foot switch
//! (Q44), and global hotkeys with Q26 typing-focus safety.

pub mod auth;
pub mod command;
pub mod console_key;
mod console_signals;
mod console_values;
pub mod error;
pub mod gpio_serial;
pub mod hotkeys;
pub mod http_api;
mod http_routes;
pub mod mackie;
pub mod midi;
pub mod mixing_station;
pub mod osc;
pub mod radio;
pub mod remote_key;
pub mod sides_companion;
pub mod web_companion;
pub mod ws;
mod ws_client;

pub use auth::{
    validate_safe_route_path, BindMode, CompanionAuth, CompanionRole, DEFAULT_HTTP_PORT,
    DEFAULT_OSC_PORT, PIN_FAILURES_BEFORE_LOCKOUT, PIN_FAILURES_OF_ALL,
};
pub use command::{ControlAction, ControlEvent, ControlSource, ControlStatus, MetadataPatch};
pub use console_key::ConsoleKey;
pub use console_values::{ConsoleInput, ConsolePort};
pub use error::{ControlError, Result};
pub use gpio_serial::{
    encode_tally_frame, parse_serial_command_line, usual_pins, GpioController, GpioPin,
    GpioPinBinding,
};
pub use hotkeys::{
    ControlProfile, FootPedalDecoder, FootPedalMap, HotkeyBackend, HotkeyChord, HotkeyMap, KeyCode,
    KeyModifiers, MockHotkeyBackend, PedalBinding, PedalSlot,
};
pub use http_api::{HttpControlServer, HttpServerConfig};
pub use mackie::{MackieSurface, StripState, SurfaceState};
pub use midi::{
    decode_mmc_sysex, encode_mmc_sysex, parse_midi_bytes, MidiBindingKey, MidiKey, MidiMessage,
    MidiRouter, MidiRoutingResult, MmcCommand,
};
pub use mixing_station::{ConsoleChannel, ConsoleWants, MixingStation, MIXING_STATION_PORT};
pub use osc::{
    build_status_osc_messages, decode_osc_packet, encode_osc_message, osc_message_to_action,
    OscArg, OscClient, OscControlServer, OscMessage,
};
pub use radio::{EwDx, RadioChannel, RadioChannels, RadioMaker, Shure};
pub use remote_key::RemoteKey;
pub use sides_companion::{
    CompanionPinnedCue, CompanionSidesLine, CompanionSidesSync, PinCueRequest,
};
pub use web_companion::COMPANION_HTML;
pub use ws::{
    compute_ws_accept_key, read_ws_frame, write_ws_client_frame, write_ws_server_frame, WsFrame,
};
pub use ws_client::WsClient;

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-control"
}
