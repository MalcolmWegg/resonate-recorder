//! Recording drives, SD cards, the third drive, and what goes out at the end of a roll.

pub mod cards;
pub mod drive_identity;
pub mod drive_space;
pub mod roll_delivery;
pub mod third_copy;

/// Everything that is copied off the recording drives, and which drives they are.
#[derive(Default)]
pub(crate) struct Copies {
    /// Copies, reports and checksum lists to be made between takes.
    pub owed: roll_delivery::Owed,
    pub cards: cards::Cards,
    pub third: third_copy::Third,
    pub known: drive_identity::Known,
}
