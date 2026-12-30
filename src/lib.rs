pub mod feed;
pub mod store;
pub mod web;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Dunbar's number. A village, not a town square.
pub const MAX_FOLLOWS: usize = 150;
pub const MAX_POST_CHARS: usize = 2000;
