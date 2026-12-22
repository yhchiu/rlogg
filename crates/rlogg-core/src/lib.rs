//! Indexing, searching and following of very large log files.
//!
//! Nothing here depends on a GUI. Files are read with positioned reads into
//! small buffers and are never memory-mapped or loaded as a whole.

pub mod encoding;
pub mod index;
pub mod reader;
pub mod source;
