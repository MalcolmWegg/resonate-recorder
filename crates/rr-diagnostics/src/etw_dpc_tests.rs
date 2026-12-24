use super::*;

const FREQ: u64 = 10_000_000;
/// Ticks in a microsecond.
const US: i64 = 10;

fn data(start: i64, routine: u64, rest: &[u8]) -> Vec<u8> {
    let mut d = start.to_le_bytes().to_vec();
    d.extend(routine.to_le_bytes());
    d.extend(rest);
    d
}

fn block(routine: u64, start_us: i64, end_us: i64) -> KernelBlock {
    KernelBlock {
        routine,
        start: start_us * US,
        end: end_us * US,
    }
}

fn drivers() -> LoadedDrivers {
    let mut d = LoadedDrivers::default();
    d.add(0xffff_f800_0000_0000, "ntoskrnl.exe".into());
    d.add(0xffff_f800_1000_0000, "Netwtw10.sys".into());
    d.add(0xffff_f800_2000_0000, "nvlddmkm.sys".into());
    d
}
const WINDOWS: u64 = 0xffff_f800_0000_1234;
const WIFI: u64 = 0xffff_f800_1000_1234;
const NVIDIA: u64 = 0xffff_f800_2000_1234;

#[test]
fn reads_dpc_and_interrupt_events_and_nothing_else() {
    let want = KernelBlock {
        routine: WIFI,
        start: 100,
        end: 250,
    };
    for opcode in [68, 69] {
        assert_eq!(
            parse_kernel_event(opcode, 250, &data(100, WIFI, &[])),
            Some(want)
        );
    }
    // Interrupts carry more after the address.
    for opcode in [50, 67] {
        let d = data(100, WIFI, &[1, 0x51, 0, 0]);
        assert_eq!(parse_kernel_event(opcode, 250, &d), Some(want));
    }
    assert_eq!(parse_kernel_event(46, 250, &data(100, WIFI, &[])), None);
    assert_eq!(
        parse_kernel_event(68, 250, &data(100, WIFI, &[])[..12]),
        None
    );
    assert_eq!(parse_kernel_event(68, 250, &[]), None);
    assert_eq!(
        parse_kernel_event(68, 50, &data(100, WIFI, &[])),
        None,
        "ends before it starts"
    );
}

#[test]
fn an_address_belongs_to_the_driver_loaded_below_it() {
    let d = drivers();
    assert_eq!(d.at(WIFI), Some("Netwtw10.sys"));
    assert_eq!(d.at(0xffff_f800_1000_0000), Some("Netwtw10.sys"));
    assert_eq!(d.at(0xffff_f800_0fff_ffff), Some("ntoskrnl.exe"));
    assert_eq!(d.at(0x1000), None, "below all drivers");
    assert_eq!(d.at(0xffff_ffff_0000_0000), None, "far above all drivers");
}

#[test]
fn hidden_addresses_are_not_a_list_of_drivers() {
    let mut d = LoadedDrivers::default();
    d.add(0, "ntoskrnl.exe".into());
    d.add(0, "Netwtw10.sys".into());
    assert!(d.is_empty());
}

#[test]
fn ranks_by_the_longest_block() {
    let mut t = BlockTally::new(FREQ);
    for i in 0..1000 {
        t.add(0, block(WINDOWS, i * 1000, i * 1000 + 100));
    }
    t.add(1, block(WIFI, 0, 1_800));
    t.add(1, block(WIFI + 64, 5_000, 5_600));
    t.add(1, block(WIFI, 9_000, 9_010));
    let r = t.report(&drivers(), 60, 0);
    assert_eq!(r.events, 1003);
    assert_eq!(
        r.drivers[0],
        DriverBlocks {
            driver: "Netwtw10.sys".into(),
            longest_us: 1_800,
            over_limit: 2,
            count: 3,
        }
    );
    assert_eq!(r.drivers[1].driver, "ntoskrnl.exe");
    assert_eq!((r.drivers[1].longest_us, r.drivers[1].over_limit), (100, 0));
    assert!(r.is_plausible());
}

#[test]
fn an_interrupt_is_not_blamed_on_the_driver_it_interrupts() {
    let mut t = BlockTally::new(FREQ);
    // Earlier, and not part of what follows.
    t.add(0, block(WINDOWS, 0, 50));
    // Two interrupts inside a graphics DPC, and one at the same time on another processor.
    t.add(0, block(WIFI, 1_100, 2_100));
    t.add(0, block(WIFI, 2_200, 2_300));
    t.add(1, block(WINDOWS, 1_050, 1_150));
    t.add(0, block(NVIDIA, 1_000, 2_400));
    let r = t.report(&drivers(), 60, 0);
    assert_eq!(r.drivers[0].driver, "Netwtw10.sys");
    assert_eq!(r.drivers[0].longest_us, 1_000);
    assert_eq!(r.drivers[1].driver, "nvlddmkm.sys");
    assert_eq!(r.drivers[1].longest_us, 300);
}

#[test]
fn memory_stays_small_and_the_list_short() {
    let mut t = BlockTally::new(FREQ);
    for i in 0..100_000u64 {
        let at = i as i64 * 10;
        t.add((i % 7) as usize, block(WIFI + i, at, at + 5));
    }
    t.add(usize::MAX, block(WIFI, 0, 5));
    // A broken time stamp is not the longest block.
    t.add(0, block(WIFI, 0, 3_600_000_000));
    assert!(t.routines.len() <= MOST_ROUTINES + 1);
    assert!(t.ended.iter().all(|e| e.len() <= REMEMBERED_PER_CPU));
    let mut many = LoadedDrivers::default();
    for i in 0..50u64 {
        many.add(WIFI + i * 100, format!("d{i}.sys"));
    }
    let r = t.report(&many, 60, 0);
    assert_eq!(r.drivers.len(), MOST_DRIVERS);
    assert_eq!(r.events, 100_001);
}

#[test]
fn a_result_that_makes_no_sense_is_refused() {
    let good = DriverReport {
        secs: 60,
        events: 10,
        events_lost: 0,
        drivers: vec![DriverBlocks {
            driver: "a.sys".into(),
            longest_us: 1,
            over_limit: 0,
            count: 10,
        }],
    };
    assert!(good.is_plausible());
    let mut bad = good.clone();
    bad.drivers[0].driver = "a\nb".into();
    assert!(!bad.is_plausible());
    bad.drivers[0].driver = "x".repeat(101);
    assert!(!bad.is_plausible());
    let mut bad = good.clone();
    bad.drivers[0].count = 11;
    assert!(!bad.is_plausible());
    let mut bad = good.clone();
    bad.drivers = vec![good.drivers[0].clone(); MOST_DRIVERS + 1];
    assert!(!bad.is_plausible());
}
