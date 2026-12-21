//! Brute-force protection for the 6-digit LAN Companion PIN.

use rr_control::{BindMode, CompanionAuth, ControlError, PIN_FAILURES_BEFORE_LOCKOUT};

#[test]
fn locks_out_after_repeated_wrong_pins_even_for_the_right_pin() {
    let mut auth = CompanionAuth::with_pin(BindMode::LanOptIn, false, "424242").expect("pin");
    for _ in 1..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(matches!(
            auth.login_with_pin("000000"),
            Err(ControlError::AuthDenied(_))
        ));
    }
    assert!(matches!(
        auth.login_with_pin("000000"),
        Err(ControlError::RateLimited(30))
    ));
    // Locked: even the correct PIN is refused until the window expires.
    assert!(matches!(
        auth.login_with_pin("424242"),
        Err(ControlError::RateLimited(_))
    ));
}

#[test]
fn correct_pin_before_lockout_resets_the_counter() {
    let mut auth = CompanionAuth::with_pin(BindMode::LanOptIn, false, "424242").expect("pin");
    for _ in 1..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(auth.login_with_pin("111111").is_err());
    }
    assert!(auth.login_with_pin("424242").is_ok());
    for _ in 1..PIN_FAILURES_BEFORE_LOCKOUT {
        assert!(matches!(
            auth.login_with_pin("111111"),
            Err(ControlError::AuthDenied(_))
        ));
    }
}
