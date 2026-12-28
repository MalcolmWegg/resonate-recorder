//! A new take must never replace a file that is there already.

use rr_bwf::{BextChunk, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};

fn config(never_overwrite: bool) -> WriterConfig {
    let format = WavFormat::new(1, 48_000, SampleFormat::Pcm24).expect("format");
    let mut c = WriterConfig::new(format, BextChunk::default(), IxmlMetadata::default());
    c.never_overwrite = never_overwrite;
    c
}

#[test]
fn a_file_is_replaced_only_by_choice() {
    let dir = std::env::temp_dir().join(format!("rr-never-over-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("1_T01.WAV");
    std::fs::write(&path, b"the best take").expect("write");

    let e = BwfWriter::create(&path, config(true))
        .err()
        .expect("refused");
    assert!(e.is_name_taken(), "{e}");
    assert_eq!(std::fs::read(&path).expect("read"), b"the best take");

    let mut w = BwfWriter::create(dir.join("1_T01_01.WAV"), config(true)).expect("free");
    w.write_interleaved_f32(&[0.5; 480]).expect("write");
    let done = w.finalize().expect("close");
    assert_eq!(rr_bwf::read_metadata(done).expect("whole").frame_count, 480);

    // Everybody else still replaces.
    BwfWriter::create(&path, config(false)).expect("replaced");
    let now = rr_bwf::read_metadata(&path).expect("a WAV now");
    assert_eq!(now.frame_count, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A drive that is full from the start must not be littered with empty files: each one would
/// take up a name. A limit on the size of files stands in for it, in a process of its own.
#[cfg(target_os = "linux")]
#[test]
fn a_header_that_cannot_be_written_leaves_no_file() {
    const FOLDER: &str = "RR_FULL_DRIVE";
    if let Some(dir) = std::env::var_os(FOLDER) {
        let path = std::path::Path::new(&dir).join("1_T01.WAV");
        let e = BwfWriter::create(&path, config(true)).err().expect("full");
        assert!(!e.is_name_taken(), "{e}");
        assert!(!path.exists());
        return;
    }
    let dir = std::env::temp_dir().join(format!("rr-full-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let run = "ulimit -f 1; trap '' XFSZ; exec \"$0\" --exact a_header_that_cannot_be_written_leaves_no_file";
    let out = std::process::Command::new("sh")
        .args(["-c", run])
        .arg(std::env::current_exe().expect("this program"))
        .env(FOLDER, &dir)
        .output()
        .expect("runs");
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
