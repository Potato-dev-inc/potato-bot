//! The Vault in the engine (`vault.rs` has the store, `pay.rs` the payment pieces).
//!
//! - the brain's `request_payment_fill {site, amount}`: a card for the owner's private chat. The owner sees the site and the amount
//!   as the bot's words, which saved card, and the page really in front, and presses one button. The app then fills the page and
//!   answers the card; the bot is told "filled" or "declined" and never the number or the code. Every use is one click: there is
//!   no "without asking" option for a card;
//! - the brain's `request_identity {identity, why}`: the owner allows a bot once per identity (kept in `vault.json`, revocable);
//!   after that the non-secret fields are given to the bot as text;
//! - `use_saved_login` (one click on a sign-in card) and `auto_sign_in` (the login's own "without asking" switch): the password
//!   goes from the credential store to the page tool and nowhere else;
//! - `fill_payment`, the app command behind Fill and pay.
//!
//! The brain has no tool, event or message that reaches `use_saved_login`, `fill_payment` or anything that reads a secret.

use super::*;
use crate::potato::cards::{self, Kind, VaultAsk};
use crate::potato::login::{self, Secret};
use crate::potato::pay::{self, PayRequest};
use crate::potato::vault::{self, Kind as VaultKind};
use serde_json::json;

pub(super) const IDENTITY_TOOL: &str = "request_identity";
const AUTO_AGAIN_MS: i64 = 10 * 60 * 1000;
/// Posted after a fill: the bot's other programs were stopped for a moment (see `Sandbox::quiet_for_fill`).
const PAUSED_NOTE: &str = "Paused the bot's other programs while filling";

/// A saved login the sign-in card may offer: names the owner already sees in Settings > Vault. No secret.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLogin {
    pub id: String,
    pub title: String,
    pub username: String,
    pub auto_sign_in: bool,
}

fn text_arg(args: &Value, key: &str) -> String {
    args.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn store() -> &'static dyn crate::secrets::SecretBackend {
    crate::secrets::backend()
}

impl Service {
    // ---- the brain's tools -----------------------------------------------------------------------------------------

    pub(super) fn vault_tool_item(&self, ctx: &sandbox_calls::Context, call_id: &str, tool: &str, args: &Value) -> Value {
        let refuse = |code: &'static str, message: &str| protocol::sandbox_result_err(call_id, code, message, false);
        if tool == pay::TOOL && !self.vault_payments_on() {
            return refuse("VAULT_PAYMENTS_OFF", vault::PAYMENTS_OFF);
        }
        let from_routine = self.inner.lock().bots.get(&ctx.bot).is_some_and(|rt| rt.turn_routine.contains(&ctx.conversation));
        let in_dm = ctx.conversation == store::app_conversation(&ctx.bot);
        if !in_dm || !ctx.trust.is_owner() || from_routine {
            return refuse("TOOL_NOT_ALLOWED", "The Vault is for your private chat with the owner, not a group, a routine or someone else.");
        }
        let known: &[&str] = if tool == pay::TOOL { &["site", "amount"] } else { &["identity", "why"] };
        if !args.as_object().is_some_and(|o| o.keys().all(|k| known.contains(&k.as_str()))) {
            return refuse("VAULT_NO_SECRETS", &format!("{tool} takes only {}. Never put a card number, code or password in it: the owner's saved details are filled in by the app and you never see them. Nothing was asked.", known.join(" and ")));
        }
        if tool == pay::TOOL { self.payment_tool(ctx, call_id, args) } else { self.identity_tool(ctx, call_id, args) }
    }

    fn payment_tool(&self, ctx: &sandbox_calls::Context, call_id: &str, args: &Value) -> Value {
        let refuse = |code: &'static str, message: &str| protocol::sandbox_result_err(call_id, code, message, false);
        let site = match login::normalize_site(&text_arg(args, "site")) {
            Ok(site) => site,
            Err(message) => return refuse("LOGIN_BAD_SITE", message),
        };
        let amount = match pay::clean_amount(&text_arg(args, "amount")) {
            Ok(amount) => amount,
            Err(message) => return refuse("PAY_BAD_AMOUNT", message),
        };
        if !vault::load(&self.root).items.iter().any(|i| i.kind == Some(VaultKind::Card)) {
            return refuse("VAULT_NO_CARD", "Your owner has no saved card in the Vault. Ask them to add one in Settings > Vault, or to pay themselves.");
        }
        let new = cards::New {
            kind: Kind::Question,
            action: format!("{} wants to use a saved card on {} ({})", self.name_of(&ctx.bot), login::display_site(&site), amount),
            why: String::new(),
            choices: pay::choices(),
            conversation: ctx.conversation.clone(),
            command_hash: None,
            classes: Vec::new(),
            keep_going: None,
            connector: None,
            login: None,
            mcp_add: None,
            vault: Some(VaultAsk { kind: "payment".into(), site: Some(site), amount: Some(amount), item: None }),
            speaker: self.name_of(&ctx.bot),
            home: self.home_of(&ctx.bot),
        };
        self.raise_vault_card(ctx, call_id, new, "A payment card is waiting in the chat. Your turn ends now; the owner's answer comes as your next message. You never see the card number or code. Do not claim you paid before that.")
    }

    fn identity_tool(&self, ctx: &sandbox_calls::Context, call_id: &str, args: &Value) -> Value {
        let refuse = |code: &'static str, message: &str| protocol::sandbox_result_err(call_id, code, message, false);
        let identities: Vec<vault::Item> = vault::load(&self.root).items.into_iter().filter(|i| i.kind == Some(VaultKind::Identity)).collect();
        if identities.is_empty() {
            return refuse("VAULT_NO_IDENTITY", "Your owner has no saved identity in the Vault. Ask them to add one in Settings > Vault, or ask them for the details.");
        }
        let wanted = text_arg(args, "identity");
        let wanted = wanted.trim();
        let item = if wanted.is_empty() {
            match identities.as_slice() {
                [only] => only,
                many => return refuse("VAULT_WHICH", &format!("Say which identity: {}.", many.iter().map(|i| i.title.as_str()).collect::<Vec<_>>().join(", "))),
            }
        } else {
            match identities.iter().find(|i| i.title.eq_ignore_ascii_case(wanted)) {
                Some(item) => item,
                None => return refuse("VAULT_WHICH", &format!("There is no saved identity with that name. The saved ones are: {}.", identities.iter().map(|i| i.title.as_str()).collect::<Vec<_>>().join(", "))),
            }
        };
        let now = self.host.now_ms();
        if vault::approved(&self.root, &ctx.bot, &item.id) {
            vault::record_use(&self.root, &ctx.bot, &item.id, "identity", now);
            return protocol::sandbox_result_ok(call_id, json!({ "identity": item.title, "details": vault::identity_text(item) }));
        }
        let why: String = text_arg(args, "why").chars().filter(|c| !c.is_control() || *c == '\n').take(300).collect();
        let new = cards::New {
            kind: Kind::Question,
            action: format!("{} wants to use your saved identity \"{}\" (name, email, phone, address)", self.name_of(&ctx.bot), item.title),
            why,
            choices: vec!["Allow".to_string(), "Not now".to_string()],
            conversation: ctx.conversation.clone(),
            command_hash: None,
            classes: Vec::new(),
            keep_going: None,
            connector: None,
            login: None,
            mcp_add: None,
            vault: Some(VaultAsk { kind: "identity".into(), site: None, amount: None, item: Some(item.id.clone()) }),
            speaker: self.name_of(&ctx.bot),
            home: self.home_of(&ctx.bot),
        };
        self.raise_vault_card(ctx, call_id, new, "A card is waiting in the chat asking your owner to let you use that identity. Your turn ends now; their answer comes as your next message.")
    }

    fn raise_vault_card(&self, ctx: &sandbox_calls::Context, call_id: &str, new: cards::New, note: &str) -> Value {
        match cards::raise(&self.root, &ctx.bot, new, self.host.now_ms()) {
            Ok(raised) => {
                self.host.changed(&ctx.bot);
                protocol::sandbox_result_ok(call_id, json!({ "card": true, "cardId": raised.card.id, "note": note }))
            }
            Err(e) => protocol::sandbox_result_err(call_id, e.code, &e.message, false),
        }
    }

    /// The owner pressed Allow on an identity card: this bot may use that identity from now on. Returns what the bot is told.
    pub(super) fn approve_identity(&self, bot: &str, ask: &VaultAsk, now: i64) -> String {
        let item = ask.item.as_deref().unwrap_or("");
        let title = vault::find(&self.root, item).map(|i| i.title).unwrap_or_default();
        match vault::approve(&self.root, bot, item, now) {
            Ok(()) => format!("Your owner allowed you to use the saved identity \"{title}\". Call request_identity again to get the details."),
            Err(_) => "Your owner allowed it, but that identity is not in the Vault any more. Tell your owner.".to_string(),
        }
    }

    // ---- saved logins ------------------------------------------------------------------------------------------------

    /// The saved logins for the site of this open sign-in card (exact origin only), for the card's "Use saved login" button.
    pub fn vault_login_matches(&self, bot: &str, card_id: &str) -> Result<Vec<SavedLogin>> {
        let (card, site) = self.open_login_card(bot, card_id)?;
        if card.state != cards::State::Open {
            return Ok(Vec::new());
        }
        Ok(vault::logins_for(&self.root, &site)
            .into_iter()
            .map(|i| SavedLogin { id: i.id, title: i.title, username: i.username.unwrap_or_default(), auto_sign_in: i.auto_sign_in })
            .collect())
    }

    /// One click: signs in with a saved login. Takes the bot, the card and the item only; the site is the card's own, and the item
    /// must be saved for exactly that origin. The password is read from the credential store into a wiped-on-drop holder here.
    pub fn use_saved_login(&self, bot: &str, card_id: &str, item_id: &str) -> Result<AnswerOutcome> {
        let (card, site) = self.open_login_card(bot, card_id)?;
        match card.state {
            cards::State::Open => {}
            cards::State::Answered => return Err(err("POTATO_CARD_ANSWERED", "That card was already answered.")),
            cards::State::Cancelled => return Err(err("POTATO_CARD_CANCELLED", "That card was cancelled, so it cannot be answered.")),
        }
        let item = vault::find(&self.root, item_id).filter(|i| i.kind == Some(VaultKind::Login)).ok_or_else(|| err("VAULT_INVALID", "That login is not in the Vault."))?;
        // A saved login for the www twin does not match here on purpose (exact); the card itself may be on the twin (same site).
        if !item.site.as_deref().is_some_and(|s| vault::same_site(s, &site)) {
            return Err(err("VAULT_SITE_MISMATCH", "That saved login is for a different site, so it was not used."));
        }
        let password: Secret = vault::secret(store(), &item.id, "password").ok_or_else(|| err("VAULT_INVALID", "The saved password could not be read from the credential store."))?;
        let username = item.username.clone().unwrap_or_default();
        let done = self.fill_login(bot, card_id, &card, site, username, password)?;
        vault::record_use(&self.root, bot, &item.id, "sign-in", self.host.now_ms());
        Ok(done)
    }

    /// A sign-in card was just raised: a saved login for exactly that site with "Let bots sign in here without asking" signs in
    /// by itself, on another thread (the fill can take 15 seconds), and posts a note. One try per card; a failure leaves the card.
    pub(super) fn auto_sign_in(&self, bot: &str, card_id: &str, site: &str) {
        if !self.vault_auto_on() {
            return;
        }
        let Some(item) = vault::logins_for(&self.root, site).into_iter().find(|i| i.auto_sign_in) else { return };
        // A sign-in answers the card and wakes the bot, which could ask again at once: after one by itself, the next card within
        // AUTO_AGAIN_MS waits for the owner.
        let now = self.host.now_ms();
        if vault::load(&self.root).uses.iter().any(|u| u.bot == bot && u.item == item.id && u.what == "sign-in" && now - u.at < AUTO_AGAIN_MS) {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        let (bot, card_id) = (bot.to_string(), card_id.to_string());
        let spawn = self.spawner.lock().clone();
        spawn(Box::new(move || {
            if me.use_saved_login(&bot, &card_id, &item.id).is_ok() {
                me.note(&bot, "Signed in with your saved login");
            }
        }));
    }

    // ---- the payment card --------------------------------------------------------------------------------------------

    /// Fill and pay, with one saved card the owner picked. Fills the card boxes of the page in front, but only if that page is
    /// exactly the site the bot's card names; answers the card only if that worked. The number and the code are read from the
    /// credential store into wiped-on-drop holders here and go to the page tool's stdin and nowhere else.
    pub fn fill_payment(&self, bot: &str, card_id: &str, item_id: &str) -> Result<AnswerOutcome> {
        if !self.vault_payments_on() {
            return Err(err("VAULT_PAYMENTS_OFF", vault::PAYMENTS_OFF));
        }
        // One payment at a time, held from the card check to its answer: a second click waits, then finds the card answered.
        static PAYING: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _paying = PAYING.lock();
        self.require_bot(bot)?;
        let card = cards::find(&self.root, bot, card_id).ok_or_else(|| err("POTATO_CARD_NONE", "There is no such card."))?;
        let site = card.vault.as_ref().filter(|v| v.is_payment()).and_then(|v| v.site.clone()).ok_or_else(|| err("POTATO_CARD_BAD_ANSWER", "That is not a payment card."))?;
        match card.state {
            cards::State::Open => {}
            cards::State::Answered => return Err(err("POTATO_CARD_ANSWERED", "That card was already answered.")),
            cards::State::Cancelled => return Err(err("POTATO_CARD_CANCELLED", "That card was cancelled, so it cannot be answered.")),
        }
        let item = vault::find(&self.root, item_id).filter(|i| i.kind == Some(VaultKind::Card)).ok_or_else(|| err("VAULT_INVALID", "That card is not in the Vault."))?;
        let number = vault::secret(store(), &item.id, "number").ok_or_else(|| err("VAULT_INVALID", "The saved card number could not be read from the credential store."))?;
        let Some(port) = self.running_port() else {
            return Err(err("LOGIN_NO_PAGE", "The bot's computer is not running, so there is no page to fill."));
        };
        let request = PayRequest { origin: site, number, exp: item.exp.clone().unwrap_or_default(), cvc: vault::secret(store(), &item.id, "cvc"), holder: item.holder.clone() };
        let paid = self.calls.pay_fill(&port, bot, &card.conversation, request);
        if let Err(e) = &paid {
            if !pay::maybe_sent(e.code) {
                return Err(err(e.code, e.message.clone()));
            }
        }
        // Filled, or maybe sent: either way the card closes, so the owner cannot charge the card a second time by mistake.
        let now = self.host.now_ms();
        vault::record_use(&self.root, bot, &item.id, "payment", now);
        let answered = cards::answer_signed_in(&self.root, bot, card_id, self.home_of(bot).as_deref(), now)?;
        let done = self.settle_answer(bot, answered, now);
        self.note(bot, PAUSED_NOTE);
        paid.map(|()| done).map_err(|e| err(e.code, e.message))
    }
}

impl Service {
    /// Bot id to the name the owner knows it by, for "Used by" lines.
    pub fn vault_bot_names(&self) -> std::collections::HashMap<String, String> {
        store::load_bots(&self.root).unwrap_or_default().into_iter().map(|b| (b.id.clone(), self.name_of(&b.id))).collect()
    }
}
