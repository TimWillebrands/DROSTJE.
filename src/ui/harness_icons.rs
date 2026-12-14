use gpui_kit::component::{Icon, IconName};

macro_rules! bundled {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/harness-icons/",
            $file
        ))
    };
}

fn drawing(harness: &str) -> Option<&'static [u8]> {
    Some(match harness {
        "omp" => bundled!("omp.svg"),
        "pi" => bundled!("pi.svg"),
        "claude-code" => bundled!("claude-code.svg"),
        "codex" => bundled!("codex.svg"),
        "opencode" => bundled!("opencode.svg"),
        "antigravity" => bundled!("antigravity.svg"),
        _ => return None,
    })
}

pub(in crate::ui) fn harness_icon(harness: &str) -> Icon {
    drawing(harness).map_or_else(
        || Icon::new(IconName::Bot),
        |drawing| Icon::default().data(drawing),
    )
}

#[cfg(test)]
mod tests {
    use super::drawing;
    use gpui_kit::{SvgRenderer, assets::AllAssets};
    use std::{collections::HashSet, sync::Arc};

    #[test]
    fn every_conversation_harness_has_its_own_drawing_that_paints_pixels() {
        let renderer = SvgRenderer::new(Arc::new(AllAssets));
        let mut seen = HashSet::new();
        for harness in crate::harness::CONVERSATION_HARNESSES {
            let bytes = drawing(harness).unwrap_or_else(|| panic!("No icon for {harness}"));
            assert!(
                seen.insert(bytes),
                "{harness} shares another harness's icon"
            );
            let image = renderer
                .render_single_frame(bytes, 1.0)
                .unwrap_or_else(|error| panic!("Cannot render the {harness} icon: {error}"));
            let painted = image
                .as_bytes(0)
                .expect("SVG renderer returns one frame")
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] != 0)
                .count();
            assert!(painted > 20, "{harness} icon painted only {painted} pixels");
        }
        assert!(drawing("unknown").is_none());
    }
}
