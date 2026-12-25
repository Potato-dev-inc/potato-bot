//! Lend an App as a web app: the bot drives an Electron or WebView2 page through the Chrome debugging protocol (CDP), behind a
//! filtering proxy in this app. `filter` is the pure rulebook, `proxy` the pipe to the computer, `launch` the restart flow.

pub mod filter;
pub mod launch;
#[cfg(windows)]
pub mod launch_win;
pub mod manage;
pub mod proxy;
pub mod tool;

/// The port the guest relay listens on, on the computer's 127.0.0.1 (`sandbox::CDP_RELAY_PATH` is where it is installed).
pub const RELAY_PORT: u16 = 9330;

#[cfg(all(test, windows))]
mod live_proof_tests;
#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod proxy_tests;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod manage_tests;
#[cfg(test)]
mod tool_tests;
