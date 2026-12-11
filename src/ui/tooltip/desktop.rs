//! What a gerdr with a window adds to `tooltip`.

use super::*;
use crate::Gerdr;
use calloop::timer::{TimeoutAction, Timer};

impl Gerdr {
    /// Offer `tip` for what is under the pointer at `now` (see
    /// `TooltipState::offer`), and have a timer show it when it is due.
    pub fn offer_tooltip(&mut self, tip: Option<Tooltip>, now: Instant) {
        self.ui.hover.tooltip.offer(tip, now);
        let Some(due) = self.ui.hover.tooltip.due() else {
            return;
        };
        if self.ui.hover.tooltip.timed {
            return;
        }
        let show = move |_, _: &mut (), state: &mut Gerdr| {
            let now = Instant::now();
            state.ui.hover.tooltip.tick(now);
            match state.ui.hover.tooltip.due() {
                // Another tooltip took the wait over: wait for it.
                Some(due) if due > now => TimeoutAction::ToInstant(due),
                _ => {
                    state.ui.hover.tooltip.timed = false;
                    TimeoutAction::Drop
                }
            }
        };
        match self
            .loop_handle
            .insert_source(Timer::from_deadline(due), show)
        {
            Ok(_) => self.ui.hover.tooltip.timed = true,
            Err(err) => tracing::warn!("timing the tooltip: {err}"),
        }
    }
}
