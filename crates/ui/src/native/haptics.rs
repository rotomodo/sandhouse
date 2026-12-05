//! `crate::haptics` on iOS: UIKit's feedback generators. A fresh one per
//! tap is cheap, and needs no warming up for taps that follow a touch.
//!
//! Each is made with `init`/`initWithStyle:`, which Apple deprecated in
//! iOS 17.5 for ones tied to a view; those don't exist on 17.0 to 17.4,
//! which the app still runs on, and the old ones work on every version.

#![allow(deprecated)]

use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_ui_kit::{
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator, UINotificationFeedbackType,
    UISelectionFeedbackGenerator,
};

use crate::haptics::Haptic;

pub fn play(haptic: Haptic) {
    // UIKit's, so the main thread's, which is where the UI runs.
    let Some(mtm) = MainThreadMarker::new() else { return };
    match haptic {
        Haptic::Light | Haptic::Medium => {
            let style =
                if haptic == Haptic::Light { UIImpactFeedbackStyle::Light } else { UIImpactFeedbackStyle::Medium };
            UIImpactFeedbackGenerator::initWithStyle(UIImpactFeedbackGenerator::alloc(mtm), style).impactOccurred();
        }
        Haptic::Selection => {
            UISelectionFeedbackGenerator::init(UISelectionFeedbackGenerator::alloc(mtm)).selectionChanged()
        }
        Haptic::Success | Haptic::Error => {
            let kind = if haptic == Haptic::Success {
                UINotificationFeedbackType::Success
            } else {
                UINotificationFeedbackType::Error
            };
            UINotificationFeedbackGenerator::init(UINotificationFeedbackGenerator::alloc(mtm))
                .notificationOccurred(kind);
        }
    }
}
