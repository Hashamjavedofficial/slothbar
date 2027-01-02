//! Stable identities for measured things and monitoring sessions.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Identifies one measured source, such as a network adapter or a GPU.
///
/// An identity must survive a restart and must change when the underlying device is replaced,
/// even if the replacement has the same display name. Never show it in place of a name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceId(Arc<str>);

impl SourceId {
    /// Creates an identity from text that is already stable and free of personal identifiers.
    #[must_use]
    pub fn new(id: impl AsRef<str>) -> Self {
        Self(Arc::from(id.as_ref()))
    }

    /// Creates an identity from a scope and raw parts such as a hardware address.
    ///
    /// The parts are reduced to a stable 64-bit digest so they do not appear in logs or exports.
    /// The digest is an identifier, not a security boundary.
    #[must_use]
    pub fn from_parts(scope: &str, parts: &[&[u8]]) -> Self {
        // FNV-1a. The standard library hasher is not guaranteed to be stable between releases.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |byte: u8| {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for part in parts {
            for byte in (part.len() as u64).to_le_bytes() {
                mix(byte);
            }
            for byte in *part {
                mix(*byte);
            }
        }
        Self(Arc::from(format!("{scope}:{hash:016x}")))
    }

    /// The identity as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Identifies one run of the monitoring engine.
///
/// Together with a source and a minute it makes storage writes idempotent.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct SessionId(pub i64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaced_adapter_with_the_same_name_gets_a_new_identity() {
        let old = SourceId::from_parts("net", &[b"Ethernet", &[2, 0, 0, 0, 0, 1]]);
        let new = SourceId::from_parts("net", &[b"Ethernet", &[2, 0, 0, 0, 0, 2]]);
        assert_ne!(old, new);
    }

    #[test]
    fn part_boundaries_matter_and_digests_are_stable() {
        assert_ne!(
            SourceId::from_parts("x", &[b"ab", b"c"]),
            SourceId::from_parts("x", &[b"a", b"bc"])
        );
        assert_eq!(
            SourceId::from_parts("x", &[]).as_str(),
            "x:cbf29ce484222325"
        );
    }
}
