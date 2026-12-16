//! The guest script that puts one file from Windows into the bot's computer (`packages/potato-sandbox/guest/files/pm-sbx-send.sh`),
//! run as pm through `Sandbox::copy_in`. The checks that matter (the folder is not a link, the copy has the right size, no name is
//! replaced, the ` (2)` rule) are in the script, in the computer; this file only builds the argument list.

/// The folder the files land in, inside the computer.
pub const UPLOADS: &str = "/home/pm/Uploads";

/// The script: the one line of the guest file (its `#` lines are notes). One line on purpose: the gate refuses an argument
/// that holds a newline.
pub fn script() -> String {
    include_str!("../../../../../potato-sandbox/guest/files/pm-sbx-send.sh")
        .lines()
        .find(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .unwrap_or_default()
        .to_string()
}

/// `sh -c SCRIPT sh DIR NAME SIZE`: the name and size are arguments, never part of the script text.
pub fn argv(name: &str, size: u64) -> Vec<String> {
    vec!["/bin/sh".into(), "-c".into(), script(), "sh".into(), UPLOADS.into(), name.into(), size.to_string()]
}
