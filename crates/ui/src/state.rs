//! Small pieces of UI state every app needs: bottom-bar messages and arm-then-confirm.

use crate::{ARM_TIMEOUT, Tone};
use gpui::{Context, SharedString};
use std::time::Duration;

/// How long a message stays up.
pub const FLASH_OK: Duration = Duration::from_secs(4);
pub const FLASH_ERROR: Duration = Duration::from_secs(10);

/// A short-lived message for the bottom bar.
#[derive(Default)]
pub struct Flash {
    message: Option<(SharedString, Tone)>,
    generation: u64,
}

impl Flash {
    pub fn get(&self) -> Option<(&SharedString, Tone)> {
        self.message.as_ref().map(|(t, tone)| (t, *tone))
    }

    pub fn clear(&mut self) {
        self.message = None;
    }

    /// Show `text`, and clear it after [`FLASH_OK`] ([`FLASH_ERROR`] for [`Tone::Danger`]) unless a
    /// newer message replaced it. `field` points at the app's `Flash`.
    pub fn show<T: 'static>(
        app: &mut T,
        cx: &mut Context<T>,
        field: fn(&mut T) -> &mut Flash,
        text: impl Into<SharedString>,
        tone: Tone,
    ) {
        let flash = field(app);
        flash.message = Some((text.into(), tone));
        flash.generation += 1;
        let generation = flash.generation;
        let wait = if tone == Tone::Danger { FLASH_ERROR } else { FLASH_OK };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |app, cx| {
                let flash = field(app);
                if flash.generation == generation {
                    flash.message = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

/// Arm-then-confirm for destructive actions. `K` says what is armed (a PID, a tool id, `()`).
pub struct Arm<K> {
    armed: Option<K>,
    generation: u64,
}

impl<K> Default for Arm<K> {
    fn default() -> Self {
        Self { armed: None, generation: 0 }
    }
}

impl<K: PartialEq + Clone + 'static> Arm<K> {
    pub fn is(&self, key: &K) -> bool {
        self.armed.as_ref() == Some(key)
    }

    pub fn any(&self) -> bool {
        self.armed.is_some()
    }

    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// The click handler: returns true when `key` was already armed (act now), otherwise arms it,
    /// schedules the disarm after [`ARM_TIMEOUT`] and returns false.
    pub fn click<T: 'static>(app: &mut T, cx: &mut Context<T>, field: fn(&mut T) -> &mut Arm<K>, key: K) -> bool {
        let arm = field(app);
        if arm.is(&key) {
            arm.armed = None;
            cx.notify();
            return true;
        }
        arm.armed = Some(key);
        arm.generation += 1;
        let generation = arm.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARM_TIMEOUT).await;
            this.update(cx, |app, cx| {
                let arm = field(app);
                if arm.generation == generation && arm.armed.is_some() {
                    arm.armed = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
        false
    }
}
