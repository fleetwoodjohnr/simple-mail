//! Everything Simple Mail does that is not drawing a window: storage, IMAP, SMTP, rules,
//! calendars and update checks. No Tauri here, so all of it runs under `cargo test`.

pub mod account;
pub mod calendar;
pub mod content;
pub mod engine;
pub mod insight;
pub mod model;
pub mod net;
pub mod rules;
pub mod secrets;
pub mod send;
pub mod store;
pub mod suggest;
pub mod sync;
pub mod update;

/// A message fit to show the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

macro_rules! from_error {
    ($($t:ty => $what:literal),* $(,)?) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Error(format!("{}: {e}", $what))
            }
        }
    )*};
}

from_error! {
    std::io::Error => "File or network error",
    rusqlite::Error => "Database error",
    serde_json::Error => "Data error",
    async_imap::error::Error => "Mail server error",
    lettre::transport::smtp::Error => "Sending failed",
}

pub type Result<T> = std::result::Result<T, Error>;

/// Unix seconds.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `n` random bytes from the operating system.
pub fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| Error(format!("No random numbers: {e}")))?;
    Ok(bytes)
}

pub fn random_hex<const N: usize>() -> Result<String> {
    Ok(hex::encode(random_bytes::<N>()?))
}
