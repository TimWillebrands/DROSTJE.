#ifndef GPUI_GHOSTTY_BACKING_SCALE_H
#define GPUI_GHOSTTY_BACKING_SCALE_H

#import <QuartzCore/QuartzCore.h>
#include <stdint.h>

static inline void gpui_ghostty_apply_backing_scale(
    NSView *view, ghostty_surface_t surface, double width, double height, double scale
) {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    view.layer.contentsScale = scale;
    [CATransaction commit];
    ghostty_surface_set_content_scale(surface, scale, scale);
    ghostty_surface_set_size(surface, (uint32_t)(width * scale), (uint32_t)(height * scale));
}

#endif
