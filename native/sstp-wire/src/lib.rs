mod android;
mod android_io;
mod android_link;
mod android_service;
mod android_update;
mod channel;
mod config;
mod crypto;
mod driver;
mod exit;
mod ppp;
mod prefs;
mod profile;
mod session;
mod status;
mod storage;
#[cfg(test)]
mod tests;
mod tls;
#[cfg(test)]
mod tls_tests;
mod traffic;
mod transport;
mod tunnel;
mod ui;
mod update;
mod updater;
mod wake;
mod wire;

type Result<T> = std::result::Result<T, &'static str>;
