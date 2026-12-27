use slothbar_core::{Reading, Timestamp};

use super::Extra;

pub(super) struct Detail;

impl Detail {
    pub(super) const fn new() -> Self {
        Self
    }

    pub(super) fn read(&mut self, _: Timestamp) -> Extra {
        Extra {
            installed: Reading::unsupported(),
            cached: Reading::unsupported(),
            compressed: Reading::unsupported(),
            pressure: Reading::unsupported(),
        }
    }
}
