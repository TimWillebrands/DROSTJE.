#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <assert.h>
#include <stdint.h>
#include "../vendor/ghostty/include/ghostty.h"

static double content_scale_x;
static double content_scale_y;
static uint32_t size_width;
static uint32_t size_height;
static double layer_scale_at_resize;
static CALayer *observed_layer;

void ghostty_surface_set_content_scale(ghostty_surface_t surface, double x, double y) {
    assert(surface != NULL);
    content_scale_x = x;
    content_scale_y = y;
}

void ghostty_surface_set_size(ghostty_surface_t surface, uint32_t width, uint32_t height) {
    assert(surface != NULL);
    size_width = width;
    size_height = height;
    layer_scale_at_resize = observed_layer.contentsScale;
}

#include "../shim/backing_scale.h"

int main(void) {
    @autoreleasepool {
        NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 300, 200)];
        observed_layer = [CALayer layer];
        observed_layer.contentsScale = 2.0;
        [view setLayer:observed_layer];
        [view setWantsLayer:YES];
        ghostty_surface_t surface = (ghostty_surface_t)(uintptr_t)1;

        gpui_ghostty_apply_backing_scale(view, surface, 300, 200, 1.0);
        assert(observed_layer.contentsScale == 1.0);
        assert(layer_scale_at_resize == 1.0);
        assert(content_scale_x == 1.0 && content_scale_y == 1.0);
        assert(size_width == 300 && size_height == 200);

        gpui_ghostty_apply_backing_scale(view, surface, 300, 200, 2.0);
        assert(observed_layer.contentsScale == 2.0);
        assert(layer_scale_at_resize == 2.0);
        assert(content_scale_x == 2.0 && content_scale_y == 2.0);
        assert(size_width == 600 && size_height == 400);

        [view release];
    }
    puts("backing scale follows the display");
    return 0;
}
