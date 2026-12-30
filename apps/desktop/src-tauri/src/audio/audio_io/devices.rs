//! Audio interface enumeration with stable, unique device IDs.

use std::collections::HashMap;

use cpal::traits::{DeviceTrait, HostTrait};
use serde::{Deserialize, Serialize};

pub const NONE_DEVICE_ID: &str = "none";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceDto {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
    pub backend: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceListDto {
    pub inputs: Vec<AudioDeviceDto>,
    pub outputs: Vec<AudioDeviceDto>,
    pub active_input: String,
    pub active_output: String,
    pub live_active: bool,
    pub status_message: String,
    /// Why some ASIO drivers are not in the lists.
    #[serde(default)]
    pub asio_problems: Vec<String>,
}

/// Stable, unique device IDs: the device name, with ` (2)`, ` (3)` … appended for duplicates.
fn unique_device_ids(names: &[String]) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    names
        .iter()
        .map(|n| {
            let c = seen.entry(n.as_str()).or_insert(0);
            *c += 1;
            if *c == 1 {
                n.clone()
            } else {
                format!("{n} ({c})")
            }
        })
        .collect()
}

fn named_devices(host: &cpal::Host, input: bool) -> Vec<(String, String, cpal::Device)> {
    let iter: Box<dyn Iterator<Item = cpal::Device>> = if input {
        match host.input_devices() {
            Ok(it) => Box::new(it),
            Err(_) => return Vec::new(),
        }
    } else {
        match host.output_devices() {
            Ok(it) => Box::new(it),
            Err(_) => return Vec::new(),
        }
    };
    let devs: Vec<(String, cpal::Device)> = iter
        .enumerate()
        .map(|(i, d)| (d.name().unwrap_or_else(|_| format!("Device {i}")), d))
        .collect();
    let names: Vec<String> = devs.iter().map(|(n, _)| n.clone()).collect();
    unique_device_ids(&names)
        .into_iter()
        .zip(devs)
        .map(|(id, (name, d))| (id, name, d))
        .collect()
}

/// Listing devices opens each for a moment, so two threads doing it would find devices busy.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the user of a device needs of it. Only ASIO has to know beforehand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Need {
    pub rate: Option<u32>,
    /// The other direction of the same device will be used as well.
    pub both: bool,
}

pub(super) enum Kind {
    System(cpal::Device),
    /// With its name.
    #[cfg(all(windows, feature = "asio"))]
    Asio(String, super::asio::Lease),
}

/// A device ready to open. Keep it until its streams are gone: ASIO ends its driver after.
pub struct OpenDevice {
    pub(super) kind: Kind,
    /// No second one of the same model is connected (`comeback`).
    pub(super) alone: bool,
}

impl From<cpal::Device> for OpenDevice {
    fn from(dev: cpal::Device) -> Self {
        Self {
            kind: Kind::System(dev),
            alone: false,
        }
    }
}

impl OpenDevice {
    pub fn is_asio(&self) -> bool {
        !matches!(self.kind, Kind::System(_))
    }

    pub fn name(&self) -> Option<String> {
        match &self.kind {
            Kind::System(d) => d.name().ok(),
            #[cfg(all(windows, feature = "asio"))]
            Kind::Asio(name, _) => Some(name.clone()),
        }
    }

    /// What the device is set to now.
    pub fn default_config(&self, input: bool) -> Result<cpal::SupportedStreamConfig, String> {
        let got = match &self.kind {
            Kind::System(d) if input => d.default_input_config(),
            Kind::System(d) => d.default_output_config(),
            #[cfg(all(windows, feature = "asio"))]
            Kind::Asio(_, lease) => Ok(cpal::SupportedStreamConfig::new(
                if input { lease.fmt.ins } else { lease.fmt.outs },
                cpal::SampleRate(lease.fmt.rate),
                cpal::SupportedBufferSize::Unknown,
                cpal::SampleFormat::F32,
            )),
        };
        got.map_err(|e| format!("Could not query the device: {e}"))
    }

    /// Everything else it can do. ASIO runs at one setting, chosen when it starts.
    fn other_configs(&self, input: bool) -> Vec<cpal::SupportedStreamConfigRange> {
        match &self.kind {
            Kind::System(d) if input => d.supported_input_configs().map(Iterator::collect),
            Kind::System(d) => d.supported_output_configs().map(Iterator::collect),
            #[cfg(all(windows, feature = "asio"))]
            Kind::Asio(..) => return Vec::new(),
        }
        .unwrap_or_default()
    }
}

/// Find an input (or output) device by the unique ID it was listed with.
pub fn find_device(id: &str, input: bool, need: Need) -> Result<OpenDevice, String> {
    #[cfg(all(windows, feature = "asio"))]
    if id.starts_with(super::asio::PREFIX) {
        let lease = super::asio::open(id, input, need)?;
        return Ok(OpenDevice {
            kind: Kind::Asio(id.to_owned(), lease),
            alone: false,
        });
    }
    let _ = need;
    let _turn = one_at_a_time();
    let devs = named_devices(&cpal::default_host(), input);
    let ids: Vec<String> = devs.iter().map(|(i, _, _)| i.clone()).collect();
    devs.into_iter()
        .find(|(dev_id, _, _)| dev_id == id)
        .map(|(_, _, d)| OpenDevice {
            alone: super::comeback::is_alone(&ids, id),
            ..d.into()
        })
        .ok_or_else(|| why_missing(std::path::Path::new("/proc/asound"), id, input))
}

/// On Linux a device that is playing already is not in the list: it is there, but taken.
fn why_missing(asound: &std::path::Path, id: &str, input: bool) -> String {
    let part = |key: &str| {
        let rest = id.split_once(key)?.1;
        Some(rest.split(',').next().unwrap_or(rest).to_owned())
    };
    let taken = part("CARD=").is_some_and(|card| {
        let dev = part("DEV=").unwrap_or_else(|| "0".into());
        let pcm = format!("pcm{dev}{}", if input { 'c' } else { 'p' });
        std::fs::read_to_string(asound.join(card).join(pcm).join("sub0/status"))
            .is_ok_and(|s| s.trim() != "closed")
    });
    if taken {
        format!("{id} is in use already, by the outputs of this app or by another program. Turn that off or choose another device")
    } else {
        format!("Device not found: {id}")
    }
}

/// The system's default output.
pub fn default_output() -> Option<OpenDevice> {
    let dev = cpal::default_host().default_output_device()?;
    // By name, so it is known whether it is the only one of its model.
    let named = dev.name().ok().filter(|_| cfg!(windows));
    let found = named.and_then(|n| find_device(&n, false, Need::default()).ok());
    Some(found.unwrap_or_else(|| dev.into()))
}

/// The IDs of what is connected now, without ASIO.
pub(super) fn device_ids(input: bool) -> Vec<String> {
    let _turn = one_at_a_time();
    let devs = named_devices(&cpal::default_host(), input);
    devs.into_iter().map(|(id, _, _)| id).collect()
}

/// Choose an input (or output) config at `desired_sr` if the device has it, else its default.
pub fn pick_config(
    dev: &OpenDevice,
    input: bool,
    desired_sr: u32,
) -> Result<(cpal::SupportedStreamConfig, Option<String>), String> {
    let default = dev.default_config(input)?;
    if default.sample_rate().0 == desired_sr {
        return Ok((default, None));
    }
    let ranges = dev.other_configs(input);
    let default_fmt = default.sample_format();
    let best = ranges
        .into_iter()
        .filter(|r| r.min_sample_rate().0 <= desired_sr && desired_sr <= r.max_sample_rate().0)
        // Prefer the device's own channel count (what the device list reports). Sound-server
        // plugins (PulseAudio/PipeWire "pulse"/"default") accept up to 32 channels and would
        // otherwise upmix a stereo source onto fake extra inputs.
        .max_by_key(|r| {
            (
                r.channels() == default.channels(),
                r.sample_format() == default_fmt,
                r.channels(),
            )
        });
    if let Some(r) = best {
        return Ok((r.with_sample_rate(cpal::SampleRate(desired_sr)), None));
    }
    let actual = default.sample_rate().0;
    Ok((
        default,
        Some(format!(
            "device does not offer {desired_sr} Hz, running at {actual} Hz"
        )),
    ))
}

fn describe_device(
    dev: &cpal::Device,
    id: String,
    name: String,
    input: bool,
    backend: &str,
) -> AudioDeviceDto {
    let cfg = if input {
        dev.default_input_config()
    } else {
        dev.default_output_config()
    };
    let (channels, sample_rate) = cfg
        .map(|c| (c.channels(), c.sample_rate().0))
        .unwrap_or((2, 48_000));
    AudioDeviceDto {
        id,
        name,
        channels,
        sample_rate,
        is_default: false,
        backend: backend.to_owned(),
    }
}

/// List input (or output) devices with unique IDs, ASIO ones last.
///
/// `rolling`: during a take no ASIO driver is tried out. That starts a process for each, which
/// is no time for a surprise.
pub fn enumerate_devices(input: bool, id_prefix: &str, rolling: bool) -> Vec<AudioDeviceDto> {
    #[cfg(not(all(windows, feature = "asio")))]
    let _ = rolling;
    let _turn = one_at_a_time();
    let host = cpal::default_host();
    let backend = format!("{:?}", host.id());
    let def = if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
    .and_then(|d| d.name().ok());
    let mut marked_default = false;
    #[allow(unused_mut)]
    let mut list: Vec<AudioDeviceDto> = named_devices(&host, input)
        .into_iter()
        .map(|(id, name, dev)| {
            let mut dto = describe_device(&dev, id.clone(), id, input, &backend);
            dto.is_default = !marked_default && def.as_deref() == Some(name.as_str());
            marked_default |= dto.is_default;
            dto
        })
        .collect();
    #[cfg(all(windows, feature = "asio"))]
    list.extend(super::asio::list(input, !rolling));
    for d in &mut list {
        d.id = format!("{id_prefix}{}", d.id);
    }
    list
}

/// Enumerate OS audio interfaces without holding `SharedEngine` mutex (safe off UI thread).
pub fn enumerate_cpal_devices(
    (active_input, active_output, live_active, status_message): (String, String, bool, String),
    rolling: bool,
) -> AudioDeviceListDto {
    let inputs = enumerate_devices(true, "", rolling);
    let outputs = enumerate_devices(false, "", rolling);
    AudioDeviceListDto {
        inputs,
        outputs,
        active_input,
        active_output,
        live_active,
        status_message,
        #[cfg(all(windows, feature = "asio"))]
        asio_problems: super::asio::problems(),
        #[cfg(not(all(windows, feature = "asio")))]
        asio_problems: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_is_taken_is_not_called_missing() {
        let dir = std::env::temp_dir().join(format!("rr-asound-{}", std::process::id()));
        let sub = dir.join("TCOUT/pcm0p/sub0");
        std::fs::create_dir_all(&sub).unwrap();
        let id = "hw:CARD=TCOUT,DEV=0";
        std::fs::write(sub.join("status"), "state: RUNNING\nowner_pid   : 7\n").unwrap();
        assert!(why_missing(&dir, id, false).contains("in use"));
        assert!(why_missing(&dir, id, true).contains("not found"));
        std::fs::write(sub.join("status"), "closed\n").unwrap();
        assert!(why_missing(&dir, id, false).contains("not found"));
        assert!(why_missing(&dir, "Speakers", false).contains("not found"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn duplicate_device_names_get_unique_ids() {
        let names = vec![
            "USB Audio".to_owned(),
            "Mic".to_owned(),
            "USB Audio".to_owned(),
            "USB Audio".to_owned(),
        ];
        assert_eq!(
            unique_device_ids(&names),
            vec!["USB Audio", "Mic", "USB Audio (2)", "USB Audio (3)"]
        );
    }
}
