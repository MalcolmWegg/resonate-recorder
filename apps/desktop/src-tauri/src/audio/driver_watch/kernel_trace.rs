//! A trace session of our own with the DPC and interrupt events of the Windows kernel, read
//! while it runs. Needs Windows 8 and an administrator.

use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rr_diagnostics::{parse_kernel_event, BlockTally, PERF_INFO_GUID};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_SYSTEM_RESOURCES};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, OpenTraceW, ProcessTrace, StartTraceW, CONTROLTRACE_HANDLE,
    EVENT_HEADER_FLAG_PROCESSOR_INDEX, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_FLAG_DPC, EVENT_TRACE_FLAG_INTERRUPT, EVENT_TRACE_FLAG_NO_SYSCONFIG,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
    EVENT_TRACE_SYSTEM_LOGGER_MODE, PROCESSTRACE_HANDLE, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_RAW_TIMESTAMP, PROCESS_TRACE_MODE_REAL_TIME, WNODE_FLAG_TRACED_GUID,
};
use windows_sys::Win32::System::Performance::QueryPerformanceFrequency;

const SESSION: &str = "Resonate Recorder driver check";
/// Only has to differ from that of every other session.
const SESSION_GUID: GUID = GUID::from_u128(0x5b0c7a4e_93d1_4c62_8f1b_6d2e90a7c35f);
/// The performance counter, in which the kernel also notes when a block began.
const CLOCK_QPC: u32 = 1;

#[repr(C)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    /// Windows writes the name of the session here.
    name: [u16; 64],
}

fn properties() -> Properties {
    // SAFETY: plain numbers and pointers, for which zero is valid.
    let mut p: Properties = unsafe { std::mem::zeroed() };
    p.head.Wnode.BufferSize = std::mem::size_of::<Properties>() as u32;
    p.head.Wnode.Guid = SESSION_GUID;
    p.head.Wnode.ClientContext = CLOCK_QPC;
    p.head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.head.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE;
    p.head.EnableFlags =
        EVENT_TRACE_FLAG_DPC | EVENT_TRACE_FLAG_INTERRUPT | EVENT_TRACE_FLAG_NO_SYSCONFIG;
    // In KB. Windows cannot fetch more while a driver blocks, so they are there from the start.
    p.head.BufferSize = 64;
    p.head.MinimumBuffers = 64;
    p.head.MaximumBuffers = 256;
    p.head.FlushTimer = 1;
    p.head.LoggerNameOffset = std::mem::offset_of!(Properties, name) as u32;
    p
}

fn session_name() -> Vec<u16> {
    SESSION.encode_utf16().chain([0]).collect()
}

/// Ends the session, also one that a crash has left behind. Gives the number of lost events.
pub fn stop_session() -> u64 {
    let name = session_name();
    let mut p = properties();
    // SAFETY: the name ends in a zero; `p` says how large it is.
    unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            name.as_ptr(),
            &mut p.head,
            EVENT_TRACE_CONTROL_STOP,
        )
    };
    // Whole buffers are lost when this program does not fetch them in time.
    u64::from(p.head.EventsLost) + u64::from(p.head.RealTimeBuffersLost)
}

fn start_session() -> Result<(), String> {
    stop_session();
    let name = session_name();
    let mut p = properties();
    let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
    // SAFETY: as above.
    match unsafe { StartTraceW(&mut handle, name.as_ptr(), &mut p.head) } {
        0 => Ok(()),
        ERROR_ACCESS_DENIED => Err("Windows wants an administrator for this".to_owned()),
        ERROR_NO_SYSTEM_RESOURCES => {
            Err("Too many other programs are measuring. Close them and try again".to_owned())
        }
        code => Err(format!("Windows did not start to measure (code {code})")),
    }
}

/// Stops the session when it goes out of use, whatever happened.
struct Session;
impl Drop for Session {
    fn drop(&mut self) {
        stop_session();
    }
}

pub struct KernelTrace {
    _session: Session,
    reader: JoinHandle<BlockTally>,
    handle: PROCESSTRACE_HANDLE,
}

impl KernelTrace {
    pub fn start() -> Result<Self, String> {
        start_session()?;
        let session = Session;
        let (tell, opened) = mpsc::channel();
        let reader = std::thread::spawn(move || read_events(&tell));
        match opened.recv() {
            Ok(Some(handle)) => Ok(Self {
                _session: session,
                reader,
                handle: PROCESSTRACE_HANDLE { Value: handle },
            }),
            _ => Err("Windows does not hand over what it measures".to_owned()),
        }
    }

    /// Somebody else has stopped the session.
    pub fn has_ended(&self) -> bool {
        self.reader.is_finished()
    }

    /// Everything that was measured, and how many events Windows had to leave out.
    pub fn finish(self) -> Result<(BlockTally, u64), String> {
        // Hands over what is still waiting; then the reader ends by itself.
        let lost = stop_session();
        if !ends_within(&self.reader, Duration::from_secs(5)) {
            // SAFETY: the handle came from `OpenTraceW` and is closed nowhere else until then.
            unsafe { CloseTrace(self.handle) };
            if !ends_within(&self.reader, Duration::from_secs(2)) {
                return Err("Windows did not finish handing over the measurements".to_owned());
            }
        }
        let tally = self.reader.join();
        tally
            .map(|t| (t, lost))
            .map_err(|_| "The measurement broke off".to_owned())
    }
}

fn ends_within(thread: &JoinHandle<BlockTally>, time: Duration) -> bool {
    let begun = Instant::now();
    while !thread.is_finished() && begun.elapsed() < time {
        std::thread::sleep(Duration::from_millis(20));
    }
    thread.is_finished()
}

/// Runs until the session ends. Tells the handle first, or `None` if there is none.
fn read_events(tell: &mpsc::Sender<Option<u64>>) -> BlockTally {
    let mut per_sec = 0i64;
    // SAFETY: room for one number.
    unsafe { QueryPerformanceFrequency(&mut per_sec) };
    let mut tally = BlockTally::new(u64::try_from(per_sec).unwrap_or(0));
    let mut name = session_name();
    // SAFETY: plain numbers and pointers, for which zero is valid.
    let mut log: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
    log.LoggerName = name.as_mut_ptr();
    log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
        | PROCESS_TRACE_MODE_EVENT_RECORD
        | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    log.Anonymous2.EventRecordCallback = Some(on_event);
    log.Context = (&raw mut tally).cast();
    // SAFETY: `log`, `name` and `tally` live until `ProcessTrace` is back. Windows calls
    // `on_event` only from inside it, on this thread.
    unsafe {
        let handle = OpenTraceW(&mut log);
        // INVALID_PROCESSTRACE_HANDLE
        let opened = handle.Value != u64::MAX;
        let _ = tell.send(opened.then_some(handle.Value));
        if opened {
            ProcessTrace(&handle, 1, std::ptr::null(), std::ptr::null());
        }
    }
    tally
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows hands over a valid record, whose context is the tally of `read_events`.
    unsafe {
        let Some(event) = record.as_ref() else { return };
        let Some(tally) = event.UserContext.cast::<BlockTally>().as_mut() else {
            return;
        };
        let head = &event.EventHeader;
        if event.UserData.is_null() || !is_perf_info(&head.ProviderId) {
            return;
        }
        let data = std::slice::from_raw_parts(
            event.UserData.cast::<u8>(),
            usize::from(event.UserDataLength),
        );
        if let Some(block) = parse_kernel_event(head.EventDescriptor.Opcode, head.TimeStamp, data) {
            let cpu = &event.BufferContext.Anonymous;
            let cpu = if u32::from(head.Flags) & EVENT_HEADER_FLAG_PROCESSOR_INDEX != 0 {
                cpu.ProcessorIndex
            } else {
                u16::from(cpu.Anonymous.ProcessorNumber)
            };
            tally.add(usize::from(cpu), block);
        }
    }
}

fn is_perf_info(id: &GUID) -> bool {
    let want = GUID::from_u128(PERF_INFO_GUID);
    (id.data1, id.data2, id.data3, id.data4) == (want.data1, want.data2, want.data3, want.data4)
}
