mod android;
mod channel;
mod config;
mod crypto;
mod driver;
mod ppp;
mod profile;
mod session;
mod status;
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
mod wire;

type Result<T> = std::result::Result<T, &'static str>;
