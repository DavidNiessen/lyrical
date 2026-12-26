//! Everything Lyrical does without a window: reading the library, finding out
//! which tracks are playing and where, and preparing timed lyrics.

pub mod audio;
pub mod error;
pub mod library;
pub mod live;
pub mod lyrics;
pub mod models;
pub mod recognize;

pub use error::{Error, Result};
