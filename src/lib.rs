//! fileconvert library: everything except CLI parsing lives here so integration
//! tests can use it.

pub mod coordinator;
pub mod engines;
pub mod formats;
pub mod logging;
pub mod notify;
pub mod output;
pub mod proc;
pub mod registry;
pub mod router;
pub mod tools;

pub use output::ConvertError;
