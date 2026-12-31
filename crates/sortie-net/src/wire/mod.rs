//! Bit-level encoding: bounded readers and writers, quantisers and wrapping
//! sequence numbers.

pub mod bits;
pub mod quant;
pub mod seq;

/// Why a received packet could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    /// The packet ended before the field did.
    #[error("packet ends too early")]
    Truncated,
    /// A field holds a value the protocol does not allow.
    #[error("invalid value for {0}")]
    Invalid(&'static str),
}
