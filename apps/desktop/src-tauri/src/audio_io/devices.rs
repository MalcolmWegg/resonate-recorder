//! Audio interface enumeration with stable, unique device IDs.

use std::collections::HashMap;

use cpal::traits::{DeviceTrait, HostTrait};
use serde::{Deserialize, Serialize};

pub const VIRTUAL_DEVICE_ID: &str = "virtual";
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
}

/// Stable, unique device IDs: the device name, with ` (2)`, ` (3)` … appended for duplicates.
pub fn unique_device_ids(names: &[String]) -> Vec<String> {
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

/// Find an input (or output) device by the unique ID produced by [`unique_device_ids`].
pub fn find_device(host: &cpal::Host, id: &str, input: bool) -> Option<cpal::Device> {
    named_devices(host, input)
        .into_iter()
        .find(|(dev_id, _, _)| dev_id == id)
        .map(|(_, _, d)| d)
}

/// Enumerate input (or output) devices as DTOs with unique IDs.
pub fn enumerate_devices(host: &cpal::Host, input: bool, id_prefix: &str) -> Vec<AudioDeviceDto> {
    let backend = format!("{:?}", host.id());
    let def = if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
    .and_then(|d| d.name().ok());
    let mut marked_default = false;
    named_devices(host, input)
        .into_iter()
        .map(|(id, name, dev)| {
            let cfg = if input {
                dev.default_input_config()
            } else {
                dev.default_output_config()
            };
            let (ch, sr) = cfg
                .map(|c| (c.channels(), c.sample_rate().0))
                .unwrap_or((2, 48_000));
            let is_default = !marked_default && def.as_deref() == Some(name.as_str());
            marked_default |= is_default;
            AudioDeviceDto {
                id: format!("{id_prefix}{id}"),
                is_default,
                name: id,
                channels: ch,
                sample_rate: sr,
                backend: backend.clone(),
            }
        })
        .collect()
}

/// Enumerate OS audio interfaces without holding `SharedEngine` mutex (safe off UI thread).
pub fn enumerate_cpal_devices(
    active_input: String,
    active_output: String,
    live_active: bool,
    status_message: String,
) -> AudioDeviceListDto {
    let host = active_cpal_host();
    let mut inputs = enumerate_devices(&host, true, "");
    inputs.push(AudioDeviceDto {
        id: VIRTUAL_DEVICE_ID.to_owned(),
        name: "Virtual Test Signal (Demo Simulator)".to_owned(),
        channels: 16,
        sample_rate: 48_000,
        is_default: false,
        backend: "Virtual".to_owned(),
    });
    let outputs = enumerate_devices(&host, false, "");
    AudioDeviceListDto {
        inputs,
        outputs,
        active_input,
        active_output,
        live_active,
        status_message,
    }
}

pub fn active_cpal_host() -> cpal::Host {
    #[cfg(feature = "asio")]
    {
        if let Ok(asio) = cpal::host_from_id(cpal::HostId::Asio) {
            return asio;
        }
    }
    cpal::default_host()
}

#[cfg(test)]
mod tests {
    use super::*;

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
