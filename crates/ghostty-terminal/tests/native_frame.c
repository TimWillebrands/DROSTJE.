#include <assert.h>
#include "../shim/native_frame.h"

int main(void) {
    gpui_ghostty_frame frame = {0};
    const uint8_t rgba[] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16};
    const uint8_t bgra[] = {3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12, 15, 14, 13, 16};
    assert(gpui_ghostty_frame_update(&frame, rgba, sizeof(rgba), 2, 2));
    assert(frame.width == 2 && frame.height == 2 && frame.length == sizeof(rgba));
    assert(memcmp(frame.pixels, bgra, sizeof(bgra)) == 0);
    assert(!gpui_ghostty_frame_update(&frame, rgba, 15, 2, 2));
    assert(!gpui_ghostty_frame_update(&frame, rgba, 16, UINT32_MAX, UINT32_MAX));
    assert(!gpui_ghostty_frame_update(&frame, rgba, 0, 0, 2));
    assert(frame.width == 2 && frame.height == 2 && frame.length == 16);
    assert(gpui_ghostty_frame_update(&frame, rgba, 4, 1, 1));
    assert(frame.width == 1 && frame.height == 1 && frame.length == 4);
    free(frame.pixels);
    return 0;
}
