use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;

use crate::errors::AppError;

#[derive(Debug, Clone, Serialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedInputDeviceKind {
    SystemDefault,
    Configured,
    FallbackToDefault,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ResolvedInputDeviceInfo {
    pub selected_name: String,
    pub configured_name: Option<String>,
    pub default_name: Option<String>,
    pub selection_kind: ResolvedInputDeviceKind,
}

pub(crate) fn resolve_input_device_selection(
    configured_name: Option<&str>,
    available_names: &[String],
    default_name: Option<&str>,
) -> Result<ResolvedInputDeviceInfo, AppError> {
    let normalized_default = default_name
        .filter(|name| available_names.iter().any(|candidate| candidate == name))
        .map(|name| name.to_string());

    let normalized_configured = configured_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string());

    if available_names.is_empty() {
        return Err(AppError::Audio("No input device found".to_string()));
    }

    if let Some(configured) = normalized_configured.clone() {
        if available_names.iter().any(|candidate| candidate == &configured) {
            return Ok(ResolvedInputDeviceInfo {
                selected_name: configured.clone(),
                configured_name: Some(configured),
                default_name: normalized_default,
                selection_kind: ResolvedInputDeviceKind::Configured,
            });
        }

        let selected_name = normalized_default.clone().ok_or_else(|| {
            AppError::Audio("No default input device found".to_string())
        })?;

        return Ok(ResolvedInputDeviceInfo {
            selected_name,
            configured_name: Some(configured),
            default_name: normalized_default,
            selection_kind: ResolvedInputDeviceKind::FallbackToDefault,
        });
    }

    let selected_name = normalized_default.clone().ok_or_else(|| {
        AppError::Audio("No default input device found".to_string())
    })?;

    Ok(ResolvedInputDeviceInfo {
        selected_name,
        configured_name: None,
        default_name: normalized_default,
        selection_kind: ResolvedInputDeviceKind::SystemDefault,
    })
}

fn resolve_input_device(
    configured_name: Option<&str>,
) -> Result<(cpal::Device, ResolvedInputDeviceInfo), AppError> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());

    let devices = host
        .input_devices()
        .map_err(|e| AppError::Audio(format!("Failed to enumerate input devices: {}", e)))?
        .filter_map(|device| device.name().ok().map(|name| (device, name)))
        .collect::<Vec<_>>();

    let available_names = devices
        .iter()
        .map(|(_, name)| name.clone())
        .collect::<Vec<_>>();

    let resolved = resolve_input_device_selection(
        configured_name,
        &available_names,
        default_name.as_deref(),
    )?;

    let device = devices
        .into_iter()
        .find(|(_, name)| name == &resolved.selected_name)
        .map(|(device, _)| device)
        .ok_or_else(|| {
            AppError::Audio(format!(
                "Resolved input device '{}' is no longer available",
                resolved.selected_name
            ))
        })?;

    Ok((device, resolved))
}

pub fn get_active_input_device(
    configured_name: Option<&str>,
) -> Result<ResolvedInputDeviceInfo, AppError> {
    resolve_input_device(configured_name).map(|(_, resolved)| resolved)
}

pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());

    let mut devices = Vec::new();
    if let Ok(input_devices) = host.input_devices() {
        for device in input_devices {
            if let Ok(name) = device.name() {
                let is_default = default_name.as_ref() == Some(&name);
                devices.push(AudioDeviceInfo { name, is_default });
            }
        }
    }
    devices
}

pub struct AudioRecorder {
    samples: Arc<Mutex<Vec<f32>>>,
    is_recording: Arc<AtomicBool>,
    stream: Option<cpal::Stream>,
    pub channels: u16,
    pub sample_rate: u32,
    device_name: Option<String>,
}

impl AudioRecorder {
    pub fn new(device_name: Option<&str>) -> Result<Self, AppError> {
        let (device, resolved) = resolve_input_device(device_name)?;

        if matches!(
            resolved.selection_kind,
            ResolvedInputDeviceKind::FallbackToDefault
        ) {
            if let Some(configured) = resolved.configured_name.as_deref() {
                log::warn!(
                    "Configured input device '{}' not found, falling back to default '{}'",
                    configured,
                    resolved.selected_name
                );
            }
        }

        let config = device
            .default_input_config()
            .map_err(|e| AppError::Audio(format!("Failed to get default input config: {}", e)))?;

        let channels = config.channels();
        let sample_rate = config.sample_rate().0;

        Ok(Self {
            samples: Arc::new(Mutex::new(Vec::new())),
            is_recording: Arc::new(AtomicBool::new(false)),
            stream: None,
            channels,
            sample_rate,
            device_name: Some(resolved.selected_name),
        })
    }

    pub fn start(&mut self) -> Result<(), AppError> {
        {
            let mut samples = self
                .samples
                .lock()
                .map_err(|e| AppError::Audio(format!("Lock poisoned: {}", e)))?;
            samples.clear();
        }

        self.is_recording.store(true, Ordering::SeqCst);

        let host = cpal::default_host();
        let device = if let Some(ref name) = self.device_name {
            host.input_devices()
                .ok()
                .and_then(|mut devs| devs.find(|d| d.name().ok().as_deref() == Some(name)))
                .or_else(|| host.default_input_device())
                .ok_or_else(|| AppError::Audio("No input device found".to_string()))?
        } else {
            host.default_input_device()
                .ok_or_else(|| AppError::Audio("No default input device found".to_string()))?
        };

        let supported_config = device
            .default_input_config()
            .map_err(|e| AppError::Audio(format!("Failed to get default input config: {}", e)))?;

        // Capture device channel count before consuming the config. The callback
        // downmixes to mono inline so the stored buffer is ~1/device_channels the
        // size of the raw device stream — this is the main memory win for stereo
        // inputs (48 kHz stereo f32 = 384 KB/s → 192 KB/s after downmix).
        let device_channels = supported_config.channels() as usize;
        let sample_format = supported_config.sample_format();
        let stream_config: cpal::StreamConfig = supported_config.into();

        let samples_clone = Arc::clone(&self.samples);
        let is_recording_clone = Arc::clone(&self.is_recording);

        let err_fn = |err| {
            eprintln!("Audio stream error: {}", err);
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => device
                .build_input_stream(
                    &stream_config,
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        if is_recording_clone.load(Ordering::SeqCst) {
                            if let Ok(mut buf) = samples_clone.lock() {
                                if device_channels <= 1 {
                                    buf.extend_from_slice(data);
                                } else {
                                    buf.reserve(data.len() / device_channels);
                                    let inv_n = 1.0_f32 / device_channels as f32;
                                    for frame in data.chunks_exact(device_channels) {
                                        let mut sum = 0.0_f32;
                                        for &s in frame {
                                            sum += s;
                                        }
                                        buf.push(sum * inv_n);
                                    }
                                }
                            }
                        }
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AppError::Audio(format!("Failed to build f32 stream: {}", e)))?,
            cpal::SampleFormat::I16 => device
                .build_input_stream(
                    &stream_config,
                    move |data: &[i16], _: &cpal::InputCallbackInfo| {
                        if is_recording_clone.load(Ordering::SeqCst) {
                            if let Ok(mut buf) = samples_clone.lock() {
                                if device_channels <= 1 {
                                    buf.reserve(data.len());
                                    for &s in data {
                                        buf.push(s as f32 / 32768.0);
                                    }
                                } else {
                                    buf.reserve(data.len() / device_channels);
                                    let inv_n = 1.0_f32 / (device_channels as f32 * 32768.0);
                                    for frame in data.chunks_exact(device_channels) {
                                        let mut sum = 0.0_f32;
                                        for &s in frame {
                                            sum += s as f32;
                                        }
                                        buf.push(sum * inv_n);
                                    }
                                }
                            }
                        }
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AppError::Audio(format!("Failed to build i16 stream: {}", e)))?,
            fmt => {
                return Err(AppError::Audio(format!(
                    "Unsupported sample format: {:?}",
                    fmt
                )));
            }
        };

        stream
            .play()
            .map_err(|e| AppError::Audio(format!("Failed to start audio stream: {}", e)))?;

        self.stream = Some(stream);
        // Stored buffer is mono regardless of device channel count.
        self.channels = 1;

        Ok(())
    }

    pub fn stop(&mut self) -> Result<Vec<f32>, AppError> {
        self.is_recording.store(false, Ordering::SeqCst);
        if let Some(stream) = self.stream.take() {
            let _ = stream.pause();
            drop(stream);
        }

        let mut samples = self
            .samples
            .lock()
            .map_err(|e| AppError::Audio(format!("Lock poisoned: {}", e)))?;

        // Move the buffer out instead of cloning to avoid briefly doubling RAM
        // for long recordings (a 30-min mono 48 kHz capture is ~345 MB).
        Ok(std::mem::take(&mut *samples))
    }

    /// Returns a clone of the shared samples buffer for real-time level metering.
    pub fn samples_ref(&self) -> Arc<Mutex<Vec<f32>>> {
        Arc::clone(&self.samples)
    }

    pub fn is_recording(&self) -> bool {
        self.is_recording.load(Ordering::SeqCst)
    }

    pub fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }
}
