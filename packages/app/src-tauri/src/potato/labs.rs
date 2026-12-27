//! The three Labs switches of the Life features (`potato_life_enabled`, `potato_watch_enabled`,
//! `potato_handoff_enabled`), kept here so commands, phone routes and brain tools can check them without a settings
//! read. Each is on only when its own switch AND Potato Bot are on. Off means: no tools, no routes, no commands.
//! Fed from `live::apply_settings` (life-base: one line there).

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

pub const LIFE_KEY: &str = "potato_life_enabled";
pub const WATCH_KEY: &str = "potato_watch_enabled";
pub const HANDOFF_KEY: &str = "potato_handoff_enabled";
pub const WORKFLOWS_KEY: &str = "potato_workflows_enabled";
pub const TEMPLATES_KEY: &str = "potato_templates_enabled";
pub const TEMPLATE_LOCKS_KEY: &str = "potato_template_locks_enabled";
/// An agent on this PC as a bot's brain (`acp_host.rs`).
pub const PC_AGENTS_KEY: &str = "potato_pc_agents_enabled";

static LIFE: AtomicBool = AtomicBool::new(false);
static WATCH: AtomicBool = AtomicBool::new(false);
static HANDOFF: AtomicBool = AtomicBool::new(false);
static WORKFLOWS: AtomicBool = AtomicBool::new(false);
static TEMPLATES: AtomicBool = AtomicBool::new(false);
static TEMPLATE_LOCKS: AtomicBool = AtomicBool::new(false);
static PC_AGENTS: AtomicBool = AtomicBool::new(false);

fn flag(public: &Value, key: &str) -> bool {
    super::live::labs_on(public) && public.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Called with the public settings whenever they change (and at startup).
pub fn apply_settings(public: &Value) {
    LIFE.store(flag(public, LIFE_KEY), Ordering::SeqCst);
    WATCH.store(flag(public, WATCH_KEY), Ordering::SeqCst);
    HANDOFF.store(flag(public, HANDOFF_KEY), Ordering::SeqCst);
    WORKFLOWS.store(flag(public, WORKFLOWS_KEY), Ordering::SeqCst);
    TEMPLATES.store(flag(public, TEMPLATES_KEY), Ordering::SeqCst);
    TEMPLATE_LOCKS.store(flag(public, TEMPLATE_LOCKS_KEY), Ordering::SeqCst);
    PC_AGENTS.store(flag(public, PC_AGENTS_KEY), Ordering::SeqCst);
}

pub fn life_on() -> bool {
    LIFE.load(Ordering::SeqCst)
}
pub fn watch_on() -> bool {
    #[cfg(test)]
    if let Some(on) = WATCH_HERE.with(std::cell::Cell::get) {
        return on; // wake-core
    }
    WATCH.load(Ordering::SeqCst)
}
pub fn workflows_on() -> bool {
    #[cfg(test)]
    if let Some(on) = WORKFLOWS_HERE.with(std::cell::Cell::get) {
        return on;
    }
    WORKFLOWS.load(Ordering::SeqCst)
}
/// Templates need Workflows on too: an imported pack is mostly workflows.
pub fn templates_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEMPLATES_HERE.with(std::cell::Cell::get) {
        return on && workflows_on();
    }
    TEMPLATES.load(Ordering::SeqCst) && workflows_on()
}
/// Template locks need Templates on too.
pub fn template_locks_on() -> bool {
    #[cfg(test)]
    if let Some(on) = LOCKS_HERE.with(std::cell::Cell::get) {
        return on && templates_on();
    }
    TEMPLATE_LOCKS.load(Ordering::SeqCst) && templates_on()
}
#[cfg(test)]
pub fn set_template_locks_for_test(on: bool) {
    LOCKS_HERE.with(|here| here.set(Some(on)));
}
#[cfg(test)]
thread_local! {
    static LOCKS_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub fn set_templates_for_test(on: bool) {
    TEMPLATES_HERE.with(|here| here.set(Some(on)));
}
#[cfg(test)]
thread_local! {
    static TEMPLATES_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub fn set_workflows_for_test(on: bool) {
    WORKFLOWS_HERE.with(|here| here.set(Some(on)));
}
#[cfg(test)]
thread_local! {
    static WORKFLOWS_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
pub fn pc_agents_on() -> bool {
    #[cfg(test)]
    if let Some(on) = PC_AGENTS_HERE.with(std::cell::Cell::get) {
        return on;
    }
    PC_AGENTS.load(Ordering::SeqCst)
}
#[cfg(test)]
pub fn set_pc_agents_for_test(on: bool) {
    PC_AGENTS_HERE.with(|here| here.set(Some(on)));
}
#[cfg(test)]
thread_local! {
    static PC_AGENTS_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
pub fn handoff_on() -> bool {
    HANDOFF.load(Ordering::SeqCst)
}

/// Tests flip one switch each (never all at once, so parallel tests of different features do not race).
#[cfg(test)]
pub fn set_life_for_test(on: bool) {
    LIFE.store(on, Ordering::SeqCst);
}
#[cfg(test)]
pub fn set_watch_for_test(on: bool) {
    WATCH_HERE.with(|here| here.set(Some(on)));
}
// wake-core: the test switch counts for the test's own thread, because an owner's turn carries `capabilities.watch` and other
// tests running at the same moment compare that field.
#[cfg(test)]
thread_local! {
    static WATCH_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub fn set_handoff_for_test(on: bool) {
    HANDOFF.store(on, Ordering::SeqCst);
}

/// The plain error a switched-off part answers: `CODE: sentence`, like the other Potato commands.
pub fn off_error(name: &str) -> String {
    format!("POTATO_{}_OFF: Turn on {} in Labs first.", name.to_uppercase(), match name { "life" => "Life notebooks", "watch" => "Wake-ups", _ => "Job handoff" })
}
pub const NOT_READY: &str = "NOT_READY: This part is not built yet.";

