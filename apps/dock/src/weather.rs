//! Retained Dock cards: their window, placement and drag. (The module keeps
//! its historical name; the cards themselves are the clock, media and kin.)
#[path = "weather/card.rs"]
mod card;
#[path = "weather/placement.rs"]
mod placement;
pub(crate) use card::glass_tile;
pub use card::{Card, Face, Key, event};
pub(crate) use card::{label, moved_to_drag};
pub use placement::{
    Placement, Sizes, card_spans, cards_length, place_card, popup_origin, reserve_cards,
};
#[cfg(test)]
pub use placement::{place, reserve};

/// Only for card-owned trees: no brushes from the Dock/asset cache enter them.
/// Detach first, then explicitly release surfaces on the shared compositor.
pub(crate) fn close_tree(root: &windows::UI::Composition::ContainerVisual) {
    use windows::{
        UI::Composition::{
            CompositionDrawingSurface, CompositionSurfaceBrush, ContainerVisual, SpriteVisual,
            Visual,
        },
        core::Interface,
    };
    fn close(visual: &Visual) {
        if let Ok(container) = visual.cast::<ContainerVisual>()
            && let Ok(collection) = container.Children()
        {
            let children: Vec<_> = (&collection).into_iter().collect();
            let _ = collection.RemoveAll();
            for child in children {
                close(&child);
            }
        }
        if let Ok(sprite) = visual.cast::<SpriteVisual>()
            && let Ok(brush) = sprite.Brush()
        {
            let _ = sprite.SetBrush(None::<&windows::UI::Composition::CompositionBrush>);
            if let Ok(surface_brush) = brush.cast::<CompositionSurfaceBrush>()
                && let Ok(surface) = surface_brush.Surface()
                && let Ok(drawing) = surface.cast::<CompositionDrawingSurface>()
            {
                let _ = drawing.Close();
            }
            let _ = brush.Close();
        }
        let _ = visual.Close();
    }
    if let Ok(visual) = root.cast::<Visual>() {
        close(&visual);
    }
}
