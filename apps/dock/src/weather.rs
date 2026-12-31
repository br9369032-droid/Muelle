//! Retained cards: their window and placement. (The module keeps its
//! historical name.)
#[cfg(test)]
#[allow(dead_code)]
#[path = "weather/card.rs"]
mod card;
#[cfg(test)]
#[path = "weather/placement.rs"]
mod placement;
#[cfg(test)]
pub use card::{Card, Face, Key};
#[cfg(test)]
pub use placement::Placement;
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
