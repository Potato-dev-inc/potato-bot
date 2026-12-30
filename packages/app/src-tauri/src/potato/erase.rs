//! Delete forever (the bot list's "Delete bot..." and a group's "Delete group..."). Unlike `trash`, nothing is kept: the
//! files go now and there is no Undo. The service stops the bot's brain first and removes its keys from the OS store.
//!
//! A bot loses: its list entry, chat (and old chat), settings, brain folder (memory, notes, skills, cards, job), artifacts,
//! file-undo copies, the brain copies "Forget talk memory" kept, routines (so nothing stays scheduled), pending routine runs and history, waits, read mark, archive
//! mark, notify choice, setting-change journal, and its place in every group. Left on purpose: the daily cost totals (the
//! limits stay right), its lines in group chats, the companion and its home folder (the person's own folder), and
//! per-message sidecars (reactions, reply costs), which only name message ids.

use std::fs;
use std::path::Path;

use super::store::{self, StoreError, StoreResult};
use super::{bot_settings, custom_agents as agents, notify, routines, rooms::store as rstore, self_settings, waits, watch};

fn gone(path: &Path) -> StoreResult<()> {
    let r = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(StoreError::new("POTATO_STORE_INVALID", format!("Could not delete a file of the bot: {e}."))),
        _ => Ok(()),
    }
}

/// The OS-store names of the keys one bot owns: its own provider key, its own agents' keys, its tool servers' values and sign-ins.
pub fn secret_names(bot: &str, settings: &bot_settings::BotSettings) -> Vec<String> {
    let mut names = vec![super::service::provider_secret_name(bot)];
    for a in &settings.custom_agents {
        if let Ok(spec) = agents::parse(&a.toml) {
            names.extend(spec.secret_names.iter().map(|env| agents::agent_secret_name(bot, &a.id, env)));
        }
    }
    names.extend(settings.mcp_servers.iter().flat_map(|s| [super::mcp::env_secret(bot, &s.name), super::mcp_oauth::secret_name(bot, &s.name)]));
    names
}

/// True for a name `secret_names` can give: never the shared keys (Settings' provider key, the Go key).
pub fn is_bot_secret_name(name: &str) -> bool {
    let bot_part = |prefix: &str| name.strip_prefix(prefix).is_some_and(|rest| rest.split('_').next().is_some_and(crate::companion::model::valid_id));
    agents::is_agent_secret_name(name)
        || name.strip_prefix("potato_provider_key_").is_some_and(crate::companion::model::valid_id)
        || bot_part("potato_mcp_oauth_")
        || bot_part("potato_mcp_env_")
}

/// Removes every file of a bot (see the module note). Every step is tried; the first failure is returned at the end.
/// Returns the groups it was taken out of.
pub fn bot(root: &Path, bot: &str) -> StoreResult<Vec<String>> {
    let _files = store::files_lock();
    store::require_bot(root, bot)?;
    // The bot leaves the list first, so a half-finished clean-up never leaves a bot with no files.
    store::save_bots(root, &store::load_bots(root)?.into_iter().filter(|b| b.id != bot).collect::<Vec<_>>())?;
    let chat = store::conversation_path(root, &store::app_conversation(bot))?;
    // its locks: left behind, a new bot of this name would count as already started
    let locks = crate::acp::brains::AGENTS.iter().map(|a| gone(&crate::acp::pc_lock::dir(root, a.id, bot)));
    let mut steps: Vec<StoreResult<()>> = vec![
        gone(&chat),
        gone(&chat.with_extension("1.jsonl")),
        gone(&bot_settings::path(root, bot)?),
        gone(&store::brain_dir(root, bot)?),
        gone(&root.join("artifacts").join(bot)),
        gone(&root.join("workflows").join(bot)), // its workflows and their runs
        gone(&root.join("file-undo").join(bot)),
        gone(&root.join(super::acp_host::WORK_DIR).join(bot)),
        gone(&root.join("acp-brains").join("started").join(bot)),
        routines::forget_bot(root, bot),
        waits::forget_bot(root, bot),
        watch::forget_bot(root, bot), // wake-core
        notify::forget(root, bot),
        self_settings::forget_bot(root, bot),
        store::set_archived(root, bot, false),
        // A lock belongs to the helper it was installed into: a new helper with the same name starts free.
        crate::potato::template::lock::forget_bot(root, bot).map_err(|e| StoreError::new("POTATO_STORE_INVALID", e)),
    ];
    steps.extend(locks);
    steps.extend(old_brains(root, bot).iter().map(|p| gone(p)));
    steps.push(store::load_reads(root).and_then(|mut r| {
        r.remove(bot);
        store::write_json(&store::reads_path(root), &r, "reads.json")
    }));
    let mut changed = Vec::new();
    match rstore::load_rooms(root) {
        Ok(mut rooms) => {
            for room in rooms.iter_mut().filter(|r| r.bot_ids.iter().any(|b| b == bot)) {
                room.bot_ids.retain(|b| b != bot);
                room.off_bots.retain(|b| b != bot);
                changed.push(room.id.clone());
            }
            if !changed.is_empty() {
                steps.push(rstore::save_rooms(root, &rooms).map_err(|e| StoreError::new("POTATO_STORE_INVALID", e.to_wire())));
            }
        }
        Err(e) => steps.push(Err(StoreError::new("POTATO_STORE_INVALID", e.to_wire()))),
    }
    steps.into_iter().collect::<StoreResult<Vec<()>>>().map(|_| changed)
}

/// The brain copies "Forget talk memory" kept: `.removed/<bot>-<ms>` (all digits after the dash, so never another bot's).
fn old_brains(root: &Path, bot: &str) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(root.join(".removed")) else { return vec![] };
    let mine = |name: &str| name.strip_prefix(bot).and_then(|r| r.strip_prefix('-')).is_some_and(|ms| !ms.is_empty() && ms.bytes().all(|b| b.is_ascii_digit()));
    entries.flatten().filter(|e| e.file_name().to_str().is_some_and(mine)).map(|e| e.path()).collect()
}

/// Removes a group for good: its index entry and its lines. The bots are not touched.
pub fn room(root: &Path, room_id: &str) -> Result<(), rstore::RoomError> {
    let _files = store::files_lock();
    let path = rstore::lines_path(root, room_id).ok_or(rstore::RoomError::BadId)?;
    let mut rooms = rstore::load_rooms(root)?;
    let at = rooms.iter().position(|r| r.id == room_id).ok_or(rstore::RoomError::NotFound)?;
    rooms.remove(at);
    rstore::save_rooms(root, &rooms)?;
    if let Err(e) = watch::forget_room(root, room_id) {
        tracing::debug!(code = e.code, "could not forget the wake-ups of a deleted group"); // wake-core
    }
    gone(&path).map_err(|e| rstore::RoomError::Io(e.to_string()))
}
