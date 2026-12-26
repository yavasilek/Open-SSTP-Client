mod android;
mod config;
mod crypto;
mod ppp;
mod session;
#[cfg(test)]
mod tests;
mod transport;
mod tunnel;
mod wire;

type Result<T> = std::result::Result<T, &'static str>;
