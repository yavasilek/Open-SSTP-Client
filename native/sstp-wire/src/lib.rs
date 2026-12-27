mod android;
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
mod transport;
mod tunnel;
mod wire;

type Result<T> = std::result::Result<T, &'static str>;
