//! `rr-reports`: the sound report of a roll as PDF (PNG and SVG logos, struck-out false takes),
//! CSV, Avid ALE and REAPER `.RPP`.

pub mod ale;
pub mod csv;
pub mod error;
pub mod model;
pub mod pdf;
pub mod pdf_writer;
pub mod rpp;

pub use ale::render_avid_ale;
pub use csv::{csv_escape, render_sound_report_csv, CSV_HEADER};
pub use error::{ReportError, Result};
pub use model::{
    format_duration_tc, validate_report_data, LogoImage, PageFormat, PdfReportConfig,
    ProductionInfo, ReportCueMarker, ReportTakeEntry, ReportTrackInfo, RollReportData,
};
pub use pdf::render_sound_report_pdf;
pub use pdf_writer::{escape_pdf_string, parse_png_for_pdf, PageCanvas, ParsedPng, PdfFont};
pub use rpp::render_reaper_rpp;
