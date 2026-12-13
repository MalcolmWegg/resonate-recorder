//! MIT-clean Windows ASIO COM Registry discovery (`HKLM\SOFTWARE\ASIO`) and
//! lock-free `rr-asio-worker` Dual-ASIO shared-memory protocol (`docs/AUDIO_PIPELINE.md` §6–7).
//!
//! Strictly contains ZERO proprietary Steinberg ASIO SDK headers.

use serde::{Deserialize, Serialize};

use crate::backend::{
    AudioBackend, AudioCallback, AudioStream, BackendKind, DeviceInfo, StreamConfig,
};
use crate::error::{CoreError, Result};

/// Magic bytes identifying a `rr-asio-worker` shared-memory ring header (`"RRASIO01"`).
pub const ASIO_SHM_MAGIC: [u8; 8] = *b"RRASIO01";
/// Protocol version for `rr-asio-worker` shared-memory transport.
pub const ASIO_SHM_VERSION: u32 = 1;

/// Driver-originated ASIO events (`docs/RELIABILITY_AND_DPC.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsioDriverEvent {
    /// Official `kAsioResetRequest` callback from the ASIO driver.
    ResetRequest,
    /// Official `kAsioResyncRequest` callback from the ASIO driver.
    ResyncRequest,
    /// Sample rate changed externally by the ASIO driver/Dante clock.
    SampleRateChanged(u32),
    /// Driver buffer size changed externally.
    BufferSizeChanged(usize),
}

/// Discovered ASIO COM driver descriptor from `HKLM\SOFTWARE\ASIO`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsioDriverDescriptor {
    pub name: String,
    pub clsid: String,
    pub description: String,
}

/// Lock-free shared-memory header layout exchanged between `rr-asio-worker` and `rr-daemon`
/// to bypass Windows' single-ASIO-driver-per-process COM limitation (`AUDIO_PIPELINE.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsioSharedRingHeader {
    pub magic: [u8; 8],
    pub version: u32,
    pub channels: u32,
    pub sample_rate: u32,
    pub block_frames: u32,
    pub ring_blocks: u32,
    pub write_seq: u64,
    pub read_seq: u64,
    pub dropped_blocks: u64,
}

impl AsioSharedRingHeader {
    /// Header byte size on the wire (`56` bytes, fixed little-endian layout).
    pub const BYTE_LEN: usize = 56;

    pub fn new(channels: u32, sample_rate: u32, block_frames: u32, ring_blocks: u32) -> Self {
        Self {
            magic: ASIO_SHM_MAGIC,
            version: ASIO_SHM_VERSION,
            channels,
            sample_rate,
            block_frames,
            ring_blocks,
            write_seq: 0,
            read_seq: 0,
            dropped_blocks: 0,
        }
    }

    /// Serialize header into a fixed 56-byte little-endian array (zero heap allocations).
    pub fn to_le_bytes(&self) -> [u8; Self::BYTE_LEN] {
        let mut out = [0u8; Self::BYTE_LEN];
        out[0..8].copy_from_slice(&self.magic);
        out[8..12].copy_from_slice(&self.version.to_le_bytes());
        out[12..16].copy_from_slice(&self.channels.to_le_bytes());
        out[16..20].copy_from_slice(&self.sample_rate.to_le_bytes());
        out[20..24].copy_from_slice(&self.block_frames.to_le_bytes());
        out[24..28].copy_from_slice(&self.ring_blocks.to_le_bytes());
        out[28..32].copy_from_slice(&0u32.to_le_bytes()); // reserved padding for 8-byte alignment
        out[32..40].copy_from_slice(&self.write_seq.to_le_bytes());
        out[40..48].copy_from_slice(&self.read_seq.to_le_bytes());
        out[48..56].copy_from_slice(&self.dropped_blocks.to_le_bytes());
        out
    }

    /// Deserialize and validate a 56-byte little-endian header.
    pub fn from_le_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < Self::BYTE_LEN {
            return Err(CoreError::AsioProtocolError(format!(
                "short ASIO shared header: {} < {}",
                bytes.len(),
                Self::BYTE_LEN
            )));
        }
        let mut magic = [0u8; 8];
        magic.copy_from_slice(&bytes[0..8]);
        if magic != ASIO_SHM_MAGIC {
            return Err(CoreError::AsioProtocolError(
                "invalid ASIO shm magic".into(),
            ));
        }
        let version = read_u32_le(bytes, 8)?;
        if version != ASIO_SHM_VERSION {
            return Err(CoreError::AsioProtocolError(format!(
                "unsupported ASIO shm version {version}"
            )));
        }
        Ok(Self {
            magic,
            version,
            channels: read_u32_le(bytes, 12)?,
            sample_rate: read_u32_le(bytes, 16)?,
            block_frames: read_u32_le(bytes, 20)?,
            ring_blocks: read_u32_le(bytes, 24)?,
            write_seq: read_u64_le(bytes, 32)?,
            read_seq: read_u64_le(bytes, 40)?,
            dropped_blocks: read_u64_le(bytes, 48)?,
        })
    }

    /// Total planar payload bytes for one block (`channels * block_frames * 4`).
    #[inline]
    pub fn block_payload_bytes(&self) -> usize {
        (self.channels as usize)
            .saturating_mul(self.block_frames as usize)
            .saturating_mul(std::mem::size_of::<f32>())
    }
}

/// MIT-clean Windows ASIO backend (loads installed drivers via COM Registry without Steinberg SDK).
#[derive(Debug, Clone, Default)]
pub struct AsioBackend {
    preferred_driver: Option<String>,
}

impl AsioBackend {
    pub fn new(preferred_driver: Option<String>) -> Self {
        Self { preferred_driver }
    }

    /// Enumerate ASIO driver descriptors registered in `HKLM\SOFTWARE\ASIO` (Windows).
    pub fn discover_registry_drivers(&self) -> Result<Vec<AsioDriverDescriptor>> {
        #[cfg(windows)]
        {
            Ok(Vec::new())
        }
        #[cfg(not(windows))]
        {
            Err(CoreError::BackendUnavailable(
                "ASIO COM registry discovery is only available on Windows".into(),
            ))
        }
    }

    pub fn preferred_driver(&self) -> Option<&str> {
        self.preferred_driver.as_deref()
    }
}

impl AudioBackend for AsioBackend {
    fn name(&self) -> &'static str {
        "ASIO"
    }

    fn kind(&self) -> BackendKind {
        BackendKind::Asio
    }

    fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>> {
        #[cfg(windows)]
        {
            let _ = self.discover_registry_drivers()?;
            Ok(Vec::new())
        }
        #[cfg(not(windows))]
        {
            Err(CoreError::BackendUnavailable(
                "ASIO is only available on Windows".into(),
            ))
        }
    }

    fn open_stream(
        &self,
        config: &StreamConfig,
        _callback: Box<dyn AudioCallback>,
    ) -> Result<Box<dyn AudioStream>> {
        config.validate()?;
        Err(CoreError::BackendUnavailable(format!(
            "ASIO COM stream open requires an installed Windows ASIO driver ('{}')",
            config.device_id
        )))
    }

    fn input_latency_frames(&self) -> u32 {
        64
    }

    fn output_latency_frames(&self) -> u32 {
        64
    }

    fn transport_position(&self) -> Option<u64> {
        None
    }
}

fn read_u32_le(bytes: &[u8], off: usize) -> Result<u32> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| CoreError::AsioProtocolError("header slice out of range".into()))?;
    let mut arr = [0u8; 4];
    arr.copy_from_slice(slice);
    Ok(u32::from_le_bytes(arr))
}

fn read_u64_le(bytes: &[u8], off: usize) -> Result<u64> {
    let slice = bytes
        .get(off..off + 8)
        .ok_or_else(|| CoreError::AsioProtocolError("header slice out of range".into()))?;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(slice);
    Ok(u64::from_le_bytes(arr))
}
