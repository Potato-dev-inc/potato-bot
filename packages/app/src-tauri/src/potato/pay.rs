//! The Vault's payment card on a page: what the bot may ask, what the page tool is given and how its answer is read.
//!
//! The card number's whole trip: the OS credential store, a `Secret` here, the page tool's stdin (`browser_pay`), the page's card
//! boxes. It is cleared from the page in the same call. It is never in an argument list, a log line, a thread row, a card, a
//! job record, an answer to the bot or any file. The bot is told "filled" or "declined" and nothing else.

use serde_json::Value;

use super::login::{last_object, wipe, LoginError, Secret};

/// The brain's tool: the bot is at a payment form and asks to use one of the owner's saved cards.
pub const TOOL: &str = "request_payment_fill";

pub const FILL: &str = "Fill and pay";
pub const NOT_NOW: &str = "Not now";

pub fn choices() -> Vec<String> {
    vec![FILL.to_string(), NOT_NOW.to_string()]
}

const MAX_AMOUNT: usize = 40;

/// The amount as the bot wrote it, shown on the card as the bot's claim. Short, one line, and it has a digit.
pub fn clean_amount(raw: &str) -> Result<String, &'static str> {
    // Direction marks and zero-width characters can make an amount read differently from what it is (or hide text): dropped.
    let raw: String = raw.chars().filter(|c| !is_invisible(*c)).collect();
    let text: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || text.chars().count() > MAX_AMOUNT || text.chars().any(char::is_control) || !text.chars().any(|c| c.is_ascii_digit()) {
        return Err("Say the amount as the page shows it, for example $12.50.");
    }
    Ok(text)
}

fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}' | '\u{061C}')
}

/// What the page tool is given. Debug prints the site only.
pub struct PayRequest {
    pub origin: String,
    pub number: Secret,
    pub exp: String,
    pub cvc: Option<Secret>,
    pub holder: Option<String>,
}

impl std::fmt::Debug for PayRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PayRequest({})", self.origin)
    }
}

impl PayRequest {
    /// The one JSON line the page tool reads on stdin. The caller wipes it after the call.
    pub fn stdin_bytes(&self) -> Vec<u8> {
        let one = |text: &str| serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string());
        let mut line = format!("{{\"origin\":{},\"exp\":{},\"holder\":{}", one(&self.origin), one(&self.exp), one(self.holder.as_deref().unwrap_or(""))).into_bytes();
        for (key, secret) in [("number", Some(&self.number)), ("cvc", self.cvc.as_ref())] {
            if let Some(secret) = secret {
                let mut text = one(&secret.to_string_lossy()).into_bytes();
                line.extend_from_slice(format!(",\"{key}\":").as_bytes());
                line.extend_from_slice(&text);
                wipe(&mut text);
            }
        }
        line.extend_from_slice(b"}\n");
        line
    }
}

/// The form may have been sent (Enter was pressed, or the page tool did not say): the card is closed rather than offering a
/// second click, which could charge the card twice.
pub fn maybe_sent(code: &str) -> bool {
    matches!(code, "PAY_LEFT" | "PAY_UNSURE")
}

const USE_TAKE_OVER: &str = " Fill the card in yourself, or use Take over.";

/// Reads the `pay` command's answer. Failures are fixed sentences; the tool's own words are not passed on.
pub fn parse_pay_reply(raw: &str) -> Result<(), LoginError> {
    let Some(value) = last_object(raw) else {
        return Err(LoginError::new("PAY_UNSURE", "The browser did not answer, so it is not known whether the form was sent. Check the page with Take over before paying again."));
    };
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    Err(match value.get("code").and_then(Value::as_str).unwrap_or("") {
        "PAY_WRONG_SITE" => LoginError::new("PAY_WRONG_SITE", "The page in front is not that site, so nothing was filled."),
        "PAY_OFFSITE" => LoginError::new("PAY_OFFSITE", "This form sends your card to a different site, so it was not filled."),
        "PAY_NOT_HTTPS" => LoginError::new("PAY_NOT_HTTPS", "Paying is only for secure (https) pages, so nothing was filled."),
        "PAY_NO_FORM" => LoginError::new(
            "PAY_NO_FORM",
            format!("There is no card form on this page that the app can fill (many shops show the card boxes inside a frame from their payment company).{USE_TAKE_OVER}"),
        ),
        "PAY_LEFT" => LoginError::new("PAY_LEFT", "The form was submitted, but the card could not be cleared from the page, so the bot's browser left the page. Check with the shop whether it was paid before paying again."),
        "PAY_UNSURE" => LoginError::new("PAY_UNSURE", "Something went wrong after the form was sent, so it is not known whether it was paid. Check the page with Take over before paying again."),
        _ => LoginError::new("PAY_FAILED", format!("The browser could not fill the card.{USE_TAKE_OVER}")),
    })
}
