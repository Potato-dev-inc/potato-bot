//! Who is writing into a pane, on every write (`registry::write_input`).
//!
//! The invariant (`agent_runs::readiness`): Puppet Master types a run's input only with a
//! [`TypingPermit`] and presses a startup screen's keys only with a [`GatePermit`]. Keystrokes a
//! person sends (desktop terminal, phone, cockpit buttons) are theirs and pass unchanged; so do
//! answers to a prompt that was re-detected on screen, control keys Puppet Master sends on its own
//! (interrupt, exit, a second Enter for text already verified in the box), and raw input an
//! authorised API caller asked for. The tag is also what the event log and a flight recorder can
//! name as the writer.

use crate::agent_runs::readiness::{AnswerPermit, GatePermit, TypingPermit};

#[derive(Debug, Clone, Copy)]
pub enum WriteOrigin<'a> {
    /// A person's keystrokes from the desktop or a phone (terminal view, cockpit buttons, the
    /// second-opinion "send to author" a person clicked).
    User,
    /// A run's task text, with its clear sequence and Enter. Needs a fresh permit.
    Task(&'a TypingPermit),
    /// A startup screen's own dismiss keys. Needs a gate permit for exactly those keys.
    Gate(&'a GatePermit),
    /// The answer to a prompt the caller re-detected on screen right before (approval cards, the
    /// run policy's auto-approve).
    Answer,
    /// A person's decision about one prompt (a phone card, a lock-screen button): the answer typed
    /// under an `AnswerPermit` for exactly that prompt, refused when the pane printed since it was
    /// re-read or when the permit is used twice. Never a `GatePermit`.
    Decided(&'a AnswerPermit),
    /// Control keys Puppet Master sends on its own: interrupt, cancel, exit, clearing an unsent
    /// prompt, one more Enter for text already verified in the input box.
    Nudge,
    /// Raw input an authorised API caller asked for (`write_terminal_input`, `press_key`).
    #[allow(dead_code)]
    Api,
    /// The Agent Wizard answering a trust or one-time approval question in a pane IT started, in its own
    /// isolated folder (SPEC 11.16). Only `wizard/visible/registry_host.rs` writes with it, and only after the
    /// answerer's rules and the scope check; the host refuses any pane it did not start.
    WizardAnswer,
    /// A prompt sent over the agent's own protocol (OpenCode's HTTP API), never typed into the
    /// screen. Refused on the terminal path.
    Structured,
}

impl WriteOrigin<'_> {
    /// Short stable name for logs.
    pub fn tag(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Task(_) => "task",
            Self::Gate(_) => "gate",
            Self::Answer | Self::Decided(_) => "answer",
            Self::WizardAnswer => "wizard_answer",
            Self::Nudge => "nudge",
            Self::Api => "api",
            Self::Structured => "structured",
        }
    }

    /// Whether this write may go into a pane whose screen is asking a question: a person's keys, an answer to
    /// that question, a startup notice's own dismiss keys, and Esc / Ctrl+C. Never a task, an Enter or text the
    /// app or a program sends on its own.
    pub(crate) fn may_write_over_a_question(&self, text: &str, append_newline: bool) -> bool {
        let stops_only = stops_only(text, append_newline);
        match self {
            Self::User => crate::flight::tag_for(self) != crate::flight::InputTag::Agent,
            Self::Answer | Self::WizardAnswer | Self::Decided(_) | Self::Gate(_) => true,
            Self::Task(_) | Self::Nudge | Self::Api | Self::Structured => stops_only,
        }
    }

    /// Whether output printed after the question check makes this write stale once the writer is held. The app's
    /// own Enter and keys look again; Esc / Ctrl+C never do, Stop has to work while the pane prints.
    pub(crate) fn looks_again_for_output(&self, text: &str, append_newline: bool) -> bool {
        match self {
            Self::Task(_) | Self::Gate(_) | Self::Decided(_) => true,
            Self::Nudge | Self::Api => !stops_only(text, append_newline),
            Self::User | Self::Answer | Self::WizardAnswer | Self::Structured => false,
        }
    }

    /// The write path's check for a terminal write. `emitted_now` is the pane's output position
    /// right now; `agent` reads the agent process (only called for a permit's first write).
    pub(crate) fn admit_terminal_write(
        &self,
        pane_id: &str,
        text: &str,
        append_newline: bool,
        emitted_now: Option<u64>,
        agent: impl FnOnce() -> crate::pty::agent_proc::AgentProcess,
    ) -> Result<(), String> {
        match self {
            Self::Task(permit) => permit.admit(pane_id, emitted_now, agent),
            Self::Gate(permit) => permit.admit(pane_id, text, append_newline, emitted_now),
            Self::Decided(permit) => permit.admit(pane_id, emitted_now, agent),
            Self::Structured => Err(format!(
                "{}: a structured prompt is never typed into the terminal",
                crate::agent_runs::readiness::PERMIT_REFUSED
            )),
            Self::User | Self::Answer | Self::WizardAnswer | Self::Nudge | Self::Api => Ok(()),
        }
    }
}

/// Esc / Ctrl+C alone: keys that stop and can never approve.
fn stops_only(text: &str, append_newline: bool) -> bool {
    !append_newline && !text.is_empty() && text.chars().all(|c| c == '\u{1b}' || c == '\u{3}')
}

#[cfg(test)]
mod question_gate_tests {
    use super::WriteOrigin;

    #[test]
    fn only_a_persons_keys_an_answer_or_a_stop_go_into_a_question() {
        for answer in [WriteOrigin::User, WriteOrigin::Answer] {
            assert!(answer.may_write_over_a_question("", true), "{}", answer.tag());
        }
        for own in [WriteOrigin::Nudge, WriteOrigin::Api] {
            assert!(!own.may_write_over_a_question("", true), "a bare Enter");
            assert!(!own.may_write_over_a_question("y", false), "a choice key");
            assert!(!own.may_write_over_a_question("do this", true), "a task");
            assert!(own.may_write_over_a_question("\u{1b}", false), "Esc");
            assert!(own.may_write_over_a_question("\u{3}", false), "Ctrl+C");
        }
    }

    #[test]
    fn the_apps_own_enter_looks_again_for_new_output_and_stop_never_does() {
        for own in [WriteOrigin::Nudge, WriteOrigin::Api] {
            assert!(own.looks_again_for_output("", true), "{}", own.tag());
            assert!(own.looks_again_for_output("\u{15}", false), "{}", own.tag());
            assert!(!own.looks_again_for_output("\u{1b}", false), "Esc");
            assert!(!own.looks_again_for_output("\u{3}", false), "Ctrl+C");
        }
        for person in [WriteOrigin::User, WriteOrigin::Answer] {
            assert!(!person.looks_again_for_output("", true), "{}", person.tag());
        }
    }
}
