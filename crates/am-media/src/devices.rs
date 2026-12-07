//! Sound device lists for the settings and the start dialog (plan-m10 2.4, F18.2d, F18.2e).

use crate::{MediaError, Result};
use cpal::traits::{DeviceTrait, HostTrait};
use std::str::FromStr;

/// One input or output device. `id` is what the settings keep (`cpal`'s own id text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

fn name_of(d: &cpal::Device, id: &str) -> String {
    d.description()
        .map(|x| x.name().to_string())
        .unwrap_or_else(|_| id.to_string())
}

fn id_of(d: &cpal::Device) -> Option<String> {
    d.id().ok().map(|i| i.to_string())
}

fn list(inputs: bool) -> Result<Vec<DeviceInfo>> {
    let host = cpal::default_host();
    let default = if inputs {
        host.default_input_device()
    } else {
        host.default_output_device()
    };
    let default_id = default.as_ref().and_then(id_of);
    let devices = host
        .devices()
        .map_err(|e| MediaError::Device(e.to_string()))?;
    let mut out = Vec::new();
    for d in devices {
        let ok = if inputs {
            d.supports_input()
        } else {
            d.supports_output()
        };
        if !ok {
            continue;
        }
        let Some(id) = id_of(&d) else { continue };
        out.push(DeviceInfo {
            name: name_of(&d, &id),
            is_default: default_id.as_deref() == Some(id.as_str()),
            id,
        });
    }
    // the default first, then by name
    out.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Microphones and other inputs.
pub fn list_inputs() -> Result<Vec<DeviceInfo>> {
    list(true)
}

/// Outputs (what "system audio" can be recorded from).
pub fn list_outputs() -> Result<Vec<DeviceInfo>> {
    list(false)
}

/// The device with this id, or the Windows default when `id` is `None` or no longer exists.
pub(crate) fn find(inputs: bool, id: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(id) = id {
        if let Ok(parsed) = cpal::DeviceId::from_str(id) {
            if let Some(d) = host.device_by_id(&parsed) {
                return Some(d);
            }
        }
    }
    if inputs {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}

/// Name of the device `find` would pick, for the "recording from ..." line.
pub fn describe(inputs: bool, id: Option<&str>) -> Option<String> {
    let d = find(inputs, id)?;
    let i = id_of(&d).unwrap_or_default();
    Some(name_of(&d, &i))
}
