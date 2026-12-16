//! Tauri commands of Settings > Phone. Desktop only: a phone can never reach them, and none returns a token
//! (the PC never has one; it keeps only a hash). Errors are one string, `CODE: plain sentence`.

use crate::potato::phone::live::{self, PairingOut, PhoneStatus};

fn phone() -> Result<std::sync::Arc<live::Phone>, String> {
    live::phone().ok_or_else(|| "PHONE_NOT_READY: The phone server is not ready yet. Try again in a moment.".to_string())
}

/// Runs a blocking call off the UI thread (the firewall and tunnel calls wait on programs).
async fn run<T: Send + 'static>(call: impl FnOnce(std::sync::Arc<live::Phone>) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let p = phone()?;
    tauri::async_runtime::spawn_blocking(move || call(p)).await.map_err(|e| format!("INTERNAL: {e}"))?
}

#[tauri::command]
pub async fn phone_status() -> Result<PhoneStatus, String> {
    run(|p| Ok(p.status())).await
}

#[tauri::command]
pub async fn phone_pairing_start(via: Option<String>, relink_device_id: Option<String>) -> Result<PairingOut, String> {
    run(move |p| p.start_pairing(via.as_deref(), relink_device_id)).await
}

#[tauri::command]
pub async fn phone_device_revoke(device_id: String) -> Result<PhoneStatus, String> {
    run(move |p| {
        p.revoke(&device_id)?;
        Ok(p.status())
    })
    .await
}

/// "Turn on phone access": starts the phone server on the saved port (same bind as at app start) and saves the yes.
#[tauri::command]
pub async fn phone_enable() -> Result<PhoneStatus, String> {
    run(|p| {
        p.enable()?;
        Ok(p.status())
    })
    .await
}

#[tauri::command]
pub async fn phone_set_port(port: u16) -> Result<PhoneStatus, String> {
    run(move |p| {
        p.set_port(port)?;
        Ok(p.status())
    })
    .await
}

#[tauri::command]
pub async fn phone_set_custom_address(address: Option<String>) -> Result<PhoneStatus, String> {
    run(move |p| {
        p.set_custom_address(address)?;
        Ok(p.status())
    })
    .await
}

#[tauri::command]
pub async fn phone_tunnel_set(on: bool) -> Result<PhoneStatus, String> {
    run(move |p| {
        p.set_tunnel(on)?;
        Ok(p.status())
    })
    .await
}

#[tauri::command]
pub async fn phone_firewall_allow() -> Result<PhoneStatus, String> {
    run(|p| {
        p.firewall_allow()?;
        Ok(p.status())
    })
    .await
}

/// "Can control the bot's computer" for one paired phone. Only the PC can say this: the phone API has no route for it.
#[tauri::command]
pub async fn phone_device_control_set(device_id: String, on: bool) -> Result<PhoneStatus, String> {
    run(move |p| {
        p.set_computer_control(&device_id, on)?;
        Ok(p.status())
    })
    .await
}

// ---- Sign in with Discord (see potato/phone/discord_setup.rs) ----------------------------------------------------
// None of these returns a secret. The Cloudflare token and the Discord client secret arrive in one call and are dropped with it.

use crate::potato::phone::cloudflare_connect as cloudflare;
use crate::potato::phone::discord_setup as discord;

fn data_dir() -> std::path::PathBuf {
    crate::app_paths::app_data_dir()
}

#[tauri::command]
pub async fn phone_discord_status() -> Result<discord::Status, String> {
    run(|p| Ok(discord::status(&data_dir(), p.tunnel.status().url.as_deref()))).await
}

/// With no pasted token, the one "Connect Cloudflare" got (wrangler hands it over, still never shown to the page).
#[tauri::command]
pub async fn phone_discord_setup(token: Option<String>, account_id: Option<String>, client_id: Option<String>, client_secret: Option<String>) -> Result<discord::Outcome, String> {
    run(move |p| {
        let token = match token.filter(|t| !t.trim().is_empty()) {
            Some(t) => discord::Token::new(&t),
            None => cloudflare::fetch_token(&data_dir())?,
        };
        let input = discord::SetupInput { token: token.bearer(), account: account_id, client_id, client_secret };
        let outcome = discord::setup(&data_dir(), input, &discord::Endpoints::default(), |_| {})?;
        register_after(&p, &outcome);
        Ok(outcome)
    })
    .await
}

fn register_after(p: &live::Phone, outcome: &discord::Outcome) {
    if matches!(outcome, discord::Outcome::Done { .. }) {
        if let Some(url) = p.tunnel.status().url {
            discord::register_in_background(data_dir(), url);
        }
    }
}

/// "Connect Cloudflare": fetch the tools, browser sign-in, then the Worker setup. Progress is `phone_discord_status().connectStage`.
#[tauri::command]
pub async fn phone_discord_connect(account_id: Option<String>) -> Result<discord::Outcome, String> {
    run(move |p| {
        let outcome = cloudflare::connect(&data_dir(), account_id)?;
        register_after(&p, &outcome);
        Ok(outcome)
    })
    .await
}

#[tauri::command]
pub async fn phone_discord_connect_cancel() -> Result<(), String> {
    cloudflare::cancel();
    Ok(())
}

/// Makes a one-time claim code and opens the Worker's sign-in in the system browser (never inside the app).
#[tauri::command]
pub async fn phone_discord_claim() -> Result<(), String> {
    run(|_| crate::app_lifecycle::open_external_url(discord::start_claim(&data_dir())?)).await
}

#[tauri::command]
pub async fn phone_discord_owner_reset() -> Result<(), String> {
    run(|_| discord::owner_reset(&data_dir())).await
}
