#ifndef DROST_NATIVE_FRAME_H
#define DROST_NATIVE_FRAME_H

#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    uint8_t *pixels;
    size_t length;
    uint32_t width;
    uint32_t height;
} gpui_ghostty_frame;

static inline bool gpui_ghostty_frame_update(
    gpui_ghostty_frame *frame, const uint8_t *rgba, size_t length, uint32_t width, uint32_t height
) {
    if (width == 0 || height == 0 || width > SIZE_MAX / 4 / height ||
        (size_t)width * height * 4 != length || rgba == NULL) return false;
    uint8_t *pixels = realloc(frame->pixels, length);
    if (pixels == NULL) return false;
    for (size_t offset = 0; offset < length; offset += 4) {
        pixels[offset] = rgba[offset + 2];
        pixels[offset + 1] = rgba[offset + 1];
        pixels[offset + 2] = rgba[offset];
        pixels[offset + 3] = rgba[offset + 3];
    }
    frame->pixels = pixels;
    frame->length = length;
    frame->width = width;
    frame->height = height;
    return true;
}

#endif
