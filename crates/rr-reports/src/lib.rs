//! `rr-reports` — Pure-Rust broadcast Sound Report generator (PDF 1.4 with PNG/SVG logos &
//! Q21 strikethrough False Takes, RFC 4180 CSV, Avid Media Composer ALE, REAPER `.RPP`),
//! background report worker, and 1-Click DIT Wrap & Delivery Pack packager.

pub mod ale;
pub mod csv;
pub mod error;
pub mod model;
pub mod pdf;
pub mod pdf_writer;
pub mod rpp;
pub mod wrap_pack;

pub use ale::{render_avid_ale, write_avid_ale};
pub use csv::{csv_escape, render_sound_report_csv, write_sound_report_csv, CSV_HEADER};
pub use error::{ReportError, Result};
pub use model::{
    format_duration_tc, validate_report_data, LogoImage, PageFormat, PdfReportConfig,
    ProductionInfo, ReportCueMarker, ReportTakeEntry, ReportTrackInfo, RollReportData,
};
pub use pdf::{render_sound_report_pdf, write_sound_report_pdf};
pub use pdf_writer::{escape_pdf_string, parse_png_for_pdf, PageCanvas, ParsedPng, PdfFont};
pub use rpp::{render_reaper_rpp, write_reaper_rpp};
pub use wrap_pack::{
    build_dit_wrap_pack, generate_roll_report_bundle, spawn_roll_report_job, ReportBundlePaths,
    ReportJobHandle, WrapPackConfig, WrapPackReceipt,
};

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-reports"
}
