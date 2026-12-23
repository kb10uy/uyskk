mod message;
#[cfg(windows)]
pub mod pipe;

pub use message::{
    FrontendSettings, Lookup, MAX_FRAME, OkuriText, Request, Response, RomajiRule, VERSION, read_frame, write_frame,
};
