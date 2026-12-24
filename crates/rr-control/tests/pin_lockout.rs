//! Brute-force protection for the 6-digit LAN Companion PIN.

use std::net::{IpAddr, Ipv4Addr};

use rr_control::{
    BindMode, CompanionAuth, ControlError, PIN_FAILURES_BEFORE_LOCKOUT, PIN_FAILURES_OF_ALL,
};

const PAD: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));

#[test]
fn locks_out_after_repeated_wrong_pins_even_for_the_right_pin() {
    let mut auth = CompanionAuth::with_pin(BindMode::LanOptIn, false, "424242").expect("pin");
    for _ in 1..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(matches!(
            auth.login_with_pin(PAD, "000000"),
            Err(ControlError::AuthDenied(_))
        ));
    }
    assert!(matches!(
        auth.login_with_pin(PAD, "000000"),
        Err(ControlError::RateLimited(30))
    ));
    // Locked: even the correct PIN is refused until the window expires.
    assert!(matches!(
        auth.login_with_pin(PAD, "424242"),
        Err(ControlError::RateLimited(_))
    ));
}

#[test]
fn correct_pin_before_lockout_resets_the_counter() {
    let mut auth = CompanionAuth::with_pin(BindMode::LanOptIn, false, "424242").expect("pin");
    for _ in 1..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(auth.login_with_pin(PAD, "111111").is_err());
    }
    assert!(auth.login_with_pin(PAD, "424242").is_ok());
    for _ in 1..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(matches!(
            auth.login_with_pin(PAD, "111111"),
            Err(ControlError::AuthDenied(_))
        ));
    }
}

#[test]
fn wrong_pins_from_one_device_do_not_lock_out_the_others() {
    let mut auth = CompanionAuth::with_pin(BindMode::LanOptIn, false, "424242").expect("pin");
    for _ in 0..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(auth.login_with_pin(PAD, "000000").is_err());
    }
    let boom = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21));
    assert!(auth.login_with_pin(boom, "424242").is_ok());
    // The one that guessed is still out.
    assert!(auth.login_with_pin(PAD, "424242").is_err());
}

#[test]
fn guessing_from_many_addresses_locks_everybody_out() {
    let mut auth = CompanionAuth::with_pin(BindMode::LanOptIn, false, "424242").expect("pin");
    for i in 0..PIN_FAILURES_OF_ALL {
        let from = IpAddr::V4(Ipv4Addr::new(
            10,
            0,
            0,
            (i / PIN_FAILURES_BEFORE_LOCKOUT) as u8,
        ));
        assert!(auth.login_with_pin(from, "000000").is_err());
    }
    assert!(matches!(
        auth.login_with_pin(PAD, "424242"),
        Err(ControlError::RateLimited(_))
    ));
}
