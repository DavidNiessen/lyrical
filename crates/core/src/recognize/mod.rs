//! Finds the playing tracks, their positions and their share of the mix.
//!
//! [`spectrum`] turns audio into log-frequency frames. [`landmarks`] picks
//! peaks and pairs them into hashes, [`index`] looks those up across the whole
//! library at many tempos, and [`tracker`] follows the winners frame by frame.

pub mod index;
pub mod landmarks;
pub mod print;
pub mod spectrum;
pub mod tracker;
