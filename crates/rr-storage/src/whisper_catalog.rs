//! Curated offline Whisper GGML model catalog (Q53, `MIXER_JUDGMENT.md` §9).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const HF_GGML_BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// Static descriptor for a supported offline Whisper GGML model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WhisperModelSpec {
    pub id: &'static str,
    pub filename: &'static str,
    pub display_name: &'static str,
    pub language: &'static str,
    pub approx_mb: u32,
    pub recommended_default: bool,
    pub description: &'static str,
}

impl WhisperModelSpec {
    /// Canonical HTTPS download URL for this model.
    pub fn download_url(&self) -> String {
        format!("{HF_GGML_BASE_URL}/{}", self.filename)
    }
}

/// Curated offline Whisper catalog honoring Q53 (`base.en` default + Multilingual options).
pub const WHISPER_MODEL_CATALOG: &[WhisperModelSpec] = &[
    WhisperModelSpec {
        id: "tiny.en",
        filename: "ggml-tiny.en.bin",
        display_name: "Tiny English",
        language: "en",
        approx_mb: 75,
        recommended_default: false,
        description: "Ultra-fast English model for low-power cart laptops.",
    },
    WhisperModelSpec {
        id: "base.en",
        filename: "ggml-base.en.bin",
        display_name: "Base English (Recommended)",
        language: "en",
        approx_mb: 142,
        recommended_default: true,
        description: "Q53 default: balanced speed and dialogue accuracy for English sets.",
    },
    WhisperModelSpec {
        id: "small.en",
        filename: "ggml-small.en.bin",
        display_name: "Small English (High Accuracy)",
        language: "en",
        approx_mb: 466,
        recommended_default: false,
        description: "Higher accuracy English model for noisy exteriors and whisper dialogue.",
    },
    WhisperModelSpec {
        id: "base",
        filename: "ggml-base.bin",
        display_name: "Base Multilingual",
        language: "multi",
        approx_mb: 142,
        recommended_default: false,
        description: "Fast multilingual model for French/bilingual and international sets.",
    },
    WhisperModelSpec {
        id: "small",
        filename: "ggml-small.bin",
        display_name: "Small Multilingual",
        language: "multi",
        approx_mb: 466,
        recommended_default: false,
        description: "High-accuracy multilingual model for bilingual drama & documentary shoots.",
    },
];

/// Installed status for a catalog Whisper model inside the active `models_dir`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhisperModelStatus {
    pub id: String,
    pub filename: String,
    pub display_name: String,
    pub language: String,
    pub approx_mb: u32,
    pub recommended_default: bool,
    pub description: String,
    pub download_url: String,
    pub installed: bool,
    pub local_path: PathBuf,
    pub actual_bytes: u64,
    pub sha256: Option<String>,
}

/// Look up a supported Whisper model specification by ID.
pub fn find_whisper_model(model_id: &str) -> Option<&'static WhisperModelSpec> {
    WHISPER_MODEL_CATALOG.iter().find(|m| m.id == model_id)
}

/// Build an inventory status record for `spec` inside `models_dir`.
pub(crate) fn status_for_spec(
    models_dir: &Path,
    spec: &WhisperModelSpec,
    sha256: Option<String>,
) -> WhisperModelStatus {
    let local_path = models_dir.join(spec.filename);
    let actual_bytes = fs::metadata(&local_path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .unwrap_or(0);
    WhisperModelStatus {
        id: spec.id.to_owned(),
        filename: spec.filename.to_owned(),
        display_name: spec.display_name.to_owned(),
        language: spec.language.to_owned(),
        approx_mb: spec.approx_mb,
        recommended_default: spec.recommended_default,
        description: spec.description.to_owned(),
        download_url: spec.download_url(),
        installed: actual_bytes > 0,
        local_path,
        actual_bytes,
        sha256,
    }
}
