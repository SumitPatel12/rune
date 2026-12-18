//! Modal scroll-through only changes built-in wheel targeting. Pointer, keyboard,
//! canvas callbacks, accessibility and ordinary gesture hit tests use the live modal.
use super::*;
use crate::runtime::gesture_dispatch::WheelStart;

impl RuntimeCore {
    #[inline]
    fn scroll_underlay(&self) -> Option<&[bool]> {
        self.kbd.modal_scope.as_ref()?.scroll_underlay.as_deref()
    }

    // A touch pan and a drag can also use scroll_in_chain or a named handoff.
    // Only a hit explicitly picked below the inspector can cross into its underlay.
    #[inline]
    pub(super) fn starts_in_underlay(&self, start: Option<usize>) -> bool {
        self.scroll_underlay().is_some_and(|mask| start.is_some_and(|i| mask.get(i) == Some(&true)))
    }

    #[inline]
    pub(super) fn in_scroll_layer(&self, i: usize, underlay: bool) -> bool {
        self.scroll_underlay().is_none_or(|mask| mask.get(i) == Some(&underlay))
    }

    #[inline]
    pub(crate) fn wheel_allowed(&self, i: usize) -> bool {
        self.allowed(i) || self.scroll_underlay().is_some_and(|m| m.get(i) == Some(&true))
    }

    #[inline]
    pub(crate) fn is_wheel_viewport(&self, i: usize, horizontal: bool) -> bool {
        let n = &self.tree.nodes[i];
        n.scroll.is_some() && n.scroll_axes.has(horizontal) && !self.subtree_exiting(i) && self.wheel_allowed(i)
    }

    pub(crate) fn underlay_wheel_start(&self, x: f32, y: f32, start: WheelStart) -> WheelStart {
        let Some(mask) = self.scroll_underlay() else { return start };
        WheelStart::At(self.find_wheel_hit_at(x, y, |id, r| {
            let i = *self.tree.node_index.get(&id)?;
            (mask.get(i) == Some(&true)
                && !self.tree.nodes[i].handlers.wheel_passes_below
                && !self.subtree_exiting(i)
                && self.hit_contains(id, r, x, y)).then_some(i)
        }))
    }
}
