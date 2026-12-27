use slothbar_core::{Reading, Timestamp};

use super::Extra;

pub(super) const MEASURES_FREQUENCY: bool = false;

pub(super) struct Detail;

impl Detail {
    pub(super) const fn new() -> Self {
        Self
    }

    pub(super) fn read(&mut self, _: Timestamp) -> Extra {
        Extra {
            frequencies: None,
            temperature: Reading::unsupported(),
            power: Reading::unsupported(),
        }
    }
}

pub(super) fn speed_classes() -> Option<Vec<u32>> {
    None
}
