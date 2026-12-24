//! Runtime-loaded bindings to the sherpa-onnx C API (streaming recogniser).
//!
//! The libraries are installed by the user into `<models>/live-follow/lib` (see
//! `rr_storage::live_follow_pack`), so the app builds and runs without them. Struct layouts
//! mirror `sherpa-onnx/c-api/c-api.h` at v2.0.4 (Apache-2.0, k2-fsa/sherpa-onnx; same
//! definitions as the `sherpa-onnx-sys` 2.0.4 crate). `open` refuses any other library
//! version, so a mismatched layout can never be used.

use std::ffi::{c_char, c_float, CStr, CString};
use std::path::{Path, PathBuf};

use libloading::Library;

#[repr(C)]
#[derive(Clone, Copy)]
struct TransducerCfg {
    encoder: *const c_char,
    decoder: *const c_char,
    joiner: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TwoPathCfg {
    encoder: *const c_char,
    decoder: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OnePathCfg {
    model: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ModelCfg {
    transducer: TransducerCfg,
    paraformer: TwoPathCfg,
    zipformer2_ctc: OnePathCfg,
    tokens: *const c_char,
    num_threads: i32,
    provider: *const c_char,
    debug: i32,
    model_type: *const c_char,
    modeling_unit: *const c_char,
    bpe_vocab: *const c_char,
    tokens_buf: *const c_char,
    tokens_buf_size: i32,
    nemo_ctc: OnePathCfg,
    t_one_ctc: OnePathCfg,
    kaldi_model_dir: OnePathCfg,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FeatureCfg {
    sample_rate: i32,
    feature_dim: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CtcFstCfg {
    graph: *const c_char,
    max_active: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HomophoneCfg {
    dict_dir: *const c_char,
    lexicon: *const c_char,
    rule_fsts: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RecognizerCfg {
    feat_config: FeatureCfg,
    model_config: ModelCfg,
    decoding_method: *const c_char,
    max_active_paths: i32,
    enable_endpoint: i32,
    rule1_min_trailing_silence: c_float,
    rule2_min_trailing_silence: c_float,
    rule3_min_utterance_length: c_float,
    hotwords_file: *const c_char,
    hotwords_score: c_float,
    ctc_fst_decoder_config: CtcFstCfg,
    rule_fsts: *const c_char,
    rule_fars: *const c_char,
    blank_penalty: c_float,
    hotwords_buf: *const c_char,
    hotwords_buf_size: i32,
    hr: HomophoneCfg,
}

#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

type VersionFn = unsafe extern "C" fn() -> *const c_char;
type CreateRecFn = unsafe extern "C" fn(*const RecognizerCfg) -> *const Opaque;
type DestroyFn = unsafe extern "C" fn(*const Opaque);
type CreateStreamFn = unsafe extern "C" fn(*const Opaque) -> *const Opaque;
type AcceptFn = unsafe extern "C" fn(*const Opaque, i32, *const f32, i32);
type RecStreamIntFn = unsafe extern "C" fn(*const Opaque, *const Opaque) -> i32;
type RecStreamFn = unsafe extern "C" fn(*const Opaque, *const Opaque);
type ResultJsonFn = unsafe extern "C" fn(*const Opaque, *const Opaque) -> *const c_char;
type FreeStrFn = unsafe extern "C" fn(*const c_char);

struct Api {
    create_rec: CreateRecFn,
    destroy_rec: DestroyFn,
    create_stream: CreateStreamFn,
    destroy_stream: DestroyFn,
    accept: AcceptFn,
    is_ready: RecStreamIntFn,
    decode: RecStreamFn,
    result_json: ResultJsonFn,
    free_json: FreeStrFn,
    is_endpoint: RecStreamIntFn,
    reset: RecStreamFn,
}

/// Paths of the installed model files.
pub struct ModelFiles {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
}

/// One streaming recogniser with one stream. Created and used on a single worker thread.
pub struct Recognizer {
    api: Api,
    rec: *const Opaque,
    stream: *const Opaque,
    // Keep the libraries loaded for as long as the function pointers above live.
    _libs: Vec<Library>,
}

fn cstr(p: &Path) -> Result<CString, String> {
    CString::new(p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Result<T, String> {
    // SAFETY: each symbol is looked up with the exact signature declared in c-api.h v2.0.4,
    // and the library version is checked before any symbol is called.
    unsafe { lib.get::<T>(name).map(|s| *s) }
        .map_err(|e| format!("live follow library is missing a symbol: {e}"))
}

impl Recognizer {
    /// Load the libraries (C API first in `libs`, dependencies after) and build a recogniser.
    pub fn open(
        libs: &[PathBuf],
        model: &ModelFiles,
        expected_version: &str,
    ) -> Result<Self, String> {
        let mut loaded = Vec::new();
        // Load dependencies first so the C API resolves them from the pack folder.
        for path in libs.iter().skip(1).chain(libs.iter().take(1)) {
            // SAFETY: loading a library runs its initialisers; these are the pinned,
            // checksum-verified sherpa-onnx / ONNX Runtime release files.
            let lib = unsafe { Library::new(path) }
                .map_err(|e| format!("cannot load {}: {e}", path.display()))?;
            loaded.push(lib);
        }
        let main = loaded.last().ok_or("no live follow libraries configured")?;
        let version: VersionFn = sym(main, b"SherpaOnnxGetVersionStr\0")?;
        // SAFETY: returns a pointer to a static NUL-terminated string.
        let found = unsafe { CStr::from_ptr(version()) }
            .to_string_lossy()
            .into_owned();
        if found != expected_version {
            return Err(format!(
                "live follow library is v{found}, expected v{expected_version}"
            ));
        }
        let api = Api {
            create_rec: sym(main, b"SherpaOnnxCreateOnlineRecognizer\0")?,
            destroy_rec: sym(main, b"SherpaOnnxDestroyOnlineRecognizer\0")?,
            create_stream: sym(main, b"SherpaOnnxCreateOnlineStream\0")?,
            destroy_stream: sym(main, b"SherpaOnnxDestroyOnlineStream\0")?,
            accept: sym(main, b"SherpaOnnxOnlineStreamAcceptWaveform\0")?,
            is_ready: sym(main, b"SherpaOnnxIsOnlineStreamReady\0")?,
            decode: sym(main, b"SherpaOnnxDecodeOnlineStream\0")?,
            result_json: sym(main, b"SherpaOnnxGetOnlineStreamResultAsJson\0")?,
            free_json: sym(main, b"SherpaOnnxDestroyOnlineStreamResultJson\0")?,
            is_endpoint: sym(main, b"SherpaOnnxOnlineStreamIsEndpoint\0")?,
            reset: sym(main, b"SherpaOnnxOnlineStreamReset\0")?,
        };

        let (enc, dec, join, tok) = (
            cstr(&model.encoder)?,
            cstr(&model.decoder)?,
            cstr(&model.joiner)?,
            cstr(&model.tokens)?,
        );
        let cpu = CString::new("cpu").map_err(|e| e.to_string())?;
        let greedy = CString::new("greedy_search").map_err(|e| e.to_string())?;
        // SAFETY: every field is a pointer, integer or float, for which all-zero is the
        // C API's documented "unset" value; the used fields are filled in below.
        let mut cfg: RecognizerCfg = unsafe { std::mem::zeroed() };
        cfg.feat_config = FeatureCfg {
            sample_rate: 16_000,
            feature_dim: 80,
        };
        cfg.model_config.transducer = TransducerCfg {
            encoder: enc.as_ptr(),
            decoder: dec.as_ptr(),
            joiner: join.as_ptr(),
        };
        cfg.model_config.tokens = tok.as_ptr();
        cfg.model_config.num_threads = 1;
        cfg.model_config.provider = cpu.as_ptr();
        cfg.decoding_method = greedy.as_ptr();
        cfg.max_active_paths = 4;
        cfg.enable_endpoint = 1;
        cfg.rule1_min_trailing_silence = 2.4;
        cfg.rule2_min_trailing_silence = 0.8;
        cfg.rule3_min_utterance_length = 20.0;

        // SAFETY: `cfg` and the CStrings it points to outlive this call; the C API copies
        // the configuration. Null means the model failed to load.
        let rec = unsafe { (api.create_rec)(&cfg) };
        if rec.is_null() {
            return Err("live follow model failed to load".into());
        }
        // SAFETY: `rec` is a live recogniser.
        let stream = unsafe { (api.create_stream)(rec) };
        if stream.is_null() {
            // SAFETY: `rec` was created above and is not used again.
            unsafe { (api.destroy_rec)(rec) };
            return Err("live follow stream could not be created".into());
        }
        Ok(Self {
            api,
            rec,
            stream,
            _libs: loaded,
        })
    }

    /// Feed mono samples (-1..1) at `sample_rate`; the recogniser resamples to 16 kHz.
    pub fn accept(&mut self, sample_rate: u32, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let n = i32::try_from(samples.len()).unwrap_or(i32::MAX);
        // SAFETY: the stream is live and `samples` is valid for `n` floats.
        unsafe { (self.api.accept)(self.stream, sample_rate as i32, samples.as_ptr(), n) };
        // SAFETY: recogniser and stream are live.
        while unsafe { (self.api.is_ready)(self.rec, self.stream) } != 0 {
            // SAFETY: as above.
            unsafe { (self.api.decode)(self.rec, self.stream) };
        }
    }

    /// Current text of the ongoing utterance.
    pub fn text(&self) -> String {
        self.result()
            .get("text")
            .and_then(|t| t.as_str())
            .map(str::to_owned)
            .unwrap_or_default()
    }

    /// Text, tokens and the time of every token of the ongoing utterance.
    pub fn result(&self) -> serde_json::Value {
        // SAFETY: recogniser and stream are live; the returned string is freed below.
        let p = unsafe { (self.api.result_json)(self.rec, self.stream) };
        if p.is_null() {
            return serde_json::Value::Null;
        }
        // SAFETY: `p` is a NUL-terminated JSON string owned by the library.
        let json = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        // SAFETY: `p` came from GetOnlineStreamResultAsJson and is freed exactly once.
        unsafe { (self.api.free_json)(p) };
        serde_json::from_str(&json).unwrap_or_default()
    }

    /// True after a pause ends the current utterance; call `reset` to start the next one.
    pub fn is_endpoint(&self) -> bool {
        // SAFETY: recogniser and stream are live.
        unsafe { (self.api.is_endpoint)(self.rec, self.stream) != 0 }
    }

    pub fn reset(&mut self) {
        // SAFETY: recogniser and stream are live.
        unsafe { (self.api.reset)(self.rec, self.stream) };
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        // SAFETY: stream and recogniser were created by this struct and are destroyed once,
        // stream first, while the libraries are still loaded (`_libs` drops after this).
        unsafe {
            (self.api.destroy_stream)(self.stream);
            (self.api.destroy_rec)(self.rec);
        }
    }
}
