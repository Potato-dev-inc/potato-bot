//! Helper templates: a helper packed as one text file that someone else can open, read in full, fit to themselves and install
//! PAUSED. A template is outside text: every file is parsed strictly, the preview is built only from parsed data, and nothing
//! from it runs until the person has seen every step and a practice run passed on the exact file. See `docs/features`.
use std::collections::BTreeMap;

/// Path inside the template -> its text. Sorted, so a pack made twice is the same text.
pub type Files = BTreeMap<String, String>;

pub mod adapt;
pub mod export;
pub mod fetch;
pub mod helper;
pub mod install;
pub mod keyservice;
pub mod lock;
pub mod pack;
pub mod preview;
pub mod sign;
pub mod staging;

#[cfg(test)]
mod adapt_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod fetch_tests;
#[cfg(test)]
mod helper_tests;
#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod lease_tests;
#[cfg(test)]
mod lock_tests;
#[cfg(test)]
mod pack_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod sign_tests;
#[cfg(test)]
pub(crate) mod test_data;

/// The words shown wherever a seller name is: Potato never checks who a seller really is.
pub const SELLER_NOTE: &str = "Seller name is not checked by Potato";
