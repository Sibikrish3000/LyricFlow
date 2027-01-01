//! LyricFlow's engine: notices what is playing, finds its lyrics, and keeps time.

pub mod clock;
pub mod matching;
pub mod model;
pub mod parse;

pub use clock::Clock;
pub use model::{Line, Lyrics, Timing, Track, Word};
