//! A tap you feel, for the moments that deserve one, in the iOS app
//! (UIKit's feedback generators, `native::haptics`). Nothing elsewhere:
//! Macs and PCs have nothing to tap with, and browsers' vibration is
//! Android's alone and too blunt for this.
//!
//! Kept to a few, as Apple's guidelines ask, each meaning one thing:
//!
//! - `Light`: something you did went through (a message sent, a mute
//!   toggled, an item moved).
//! - `Medium`: joining a call.
//! - `Selection`: moving between screens with a swipe.
//! - `Success`: finishing something (a work item done).
//! - `Error`: something you did didn't work (any `Mutation` failing).

/// The kinds of tap; see the module comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Haptic {
    Light,
    Medium,
    Selection,
    Success,
    Error,
}

/// Plays `haptic`, where there's something to play it on.
pub fn play(haptic: Haptic) {
    #[cfg(target_os = "ios")]
    crate::native::haptics::play(haptic);
    #[cfg(not(target_os = "ios"))]
    let _ = haptic;
}
