//! The phone: a small web app and the authenticated server that feeds it, so the owner can use the bots away
//! from the PC. See `docs/PHONE-API.md` for the wire format.
//!
//! - `gate`: the one door every request passes (Host, Origin, header, token, abilities), pairing, hello, app files
//! - `api`: the v1 routes behind the door; `push_routes`: web push subscription; `ws`: the WebSocket twin of the long poll
//! - `http`: sockets and parsing; `net`: who may connect, host names, the addresses a phone can try
//! - `screen_routes`: the sandbox screen viewer and its websocket under `/screen/<sealed>/`, on the sealed link
//! - `spaces_routes`: Spaces on the phone (read and send only); `control`: the PC's saved yes to a phone controlling the bot's computer
//! - `discord`: the door `/_pm/discord-login` (a Worker-signed ticket becomes the same session a pairing code gives); `discord_setup`: one-click Worker deploy, its secrets, the owner claim
//! - `proof`: the token-bound answer that shows a phone it reached its own PC
//! - `sign_in`: a sign-in card answered from the Android app: the password arrives sealed to this PC's own key
//! - `rate`: sliding-window limits; `config`: the saved setting (on/off, port, own address)
//! - `tunnel`: the Cloudflare quick tunnel kept alive across app restarts
//! - `firewall`: reading and (on a press, with Windows asking) fixing the Windows Firewall rule
//! - `live`: the app's one phone server, the real `Env`, and the status the Settings page shows
//!
//! Nothing here trusts a caller by where it comes from. Every route but the app files, `health`, `hello` and
//! `pair` needs a device token, from a phone on the Wi-Fi or through a tunnel alike.

pub mod api;
pub mod config;
pub mod control;
pub mod discord;
pub mod cloudflare_connect;
pub mod discord_setup;
pub mod firewall;
pub mod gate;
pub mod http;
pub mod live;
pub mod net;
pub mod notify;
pub mod proof;
pub mod model_routes;
pub mod workflow_routes;
mod persona_routes;
mod today_routes;
pub mod push_routes;
pub mod rate;
pub mod screen_routes;
pub mod sign_in;
pub mod spaces_routes;
pub mod tunnel;
pub mod ws;

#[cfg(test)]
pub(in crate::potato) mod testkit;

#[cfg(test)]
mod tcp_tests;

#[cfg(test)]
mod sweep_server_tests;

#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod api_tests;

#[cfg(test)]
mod proof_tests;

#[cfg(test)]
mod sign_in_tests;

#[cfg(test)]
mod screen_tests;

#[cfg(test)]
mod spaces_tests;

#[cfg(test)]
mod control_tests;

#[cfg(test)]
mod discord_tests;
