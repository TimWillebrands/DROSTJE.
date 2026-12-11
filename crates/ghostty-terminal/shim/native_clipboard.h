#ifndef DROST_NATIVE_CLIPBOARD_H
#define DROST_NATIVE_CLIPBOARD_H

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef bool (*gpui_ghostty_approve_clipboard_cb)(void *userdata, int operation, const char *text);

static inline bool gpui_ghostty_clipboard_wants_text(const char *const *mimes, size_t count) {
    for (size_t index = 0; index < count; index++) {
        if (strcmp(mimes[index], "text/plain") == 0) return true;
    }
    return false;
}

static inline char *gpui_ghostty_clipboard_text(const ghostty_clipboard_content_s *content) {
    if (strcmp(content->mime, "text/plain") != 0 || content->len == SIZE_MAX ||
        (content->len > 0 && (content->data == NULL || memchr(content->data, 0, content->len) != NULL))) {
        return NULL;
    }
    char *text = malloc(content->len + 1);
    if (text == NULL) return NULL;
    if (content->len > 0) memcpy(text, content->data, content->len);
    text[content->len] = 0;
    return text;
}

static inline void gpui_ghostty_complete_text(
    ghostty_surface_t surface, const char *text, void *request, bool wants_text, bool list
) {
    ghostty_clipboard_content_s content = {
        .mime = "text/plain", .data = text, .len = text != NULL ? strlen(text) : 0,
    };
    const char *available[] = {"text/plain"};
    ghostty_clipboard_complete_s complete = {
        .contents = &content,
        .contents_len = text != NULL && wants_text ? 1 : 0,
        .available = available,
        .available_len = text != NULL && list ? 1 : 0,
    };
    ghostty_surface_complete_clipboard_request(surface, &complete, request);
}

static inline void gpui_ghostty_confirm_clipboard(
    ghostty_surface_t surface, const ghostty_clipboard_confirm_s *value, void *request,
    ghostty_clipboard_request_e kind, gpui_ghostty_approve_clipboard_cb approve, void *userdata
) {
    char *text = NULL;
    for (size_t index = 0; index < value->contents_len; index++) {
        text = gpui_ghostty_clipboard_text(&value->contents[index]);
        if (text != NULL) break;
    }
    int operation = kind == GHOSTTY_CLIPBOARD_REQUEST_PASTE ? 0 :
        (kind == GHOSTTY_CLIPBOARD_REQUEST_OSC_52_WRITE || kind == GHOSTTY_CLIPBOARD_REQUEST_KITTY_WRITE ? 2 : 1);
    bool approved = approve != NULL && (value->contents_len == 0 || text != NULL) &&
        approve(userdata, operation, text != NULL ? text : "");
    free(text);
    if (!approved) {
        ghostty_surface_deny_clipboard_request(surface, request);
        return;
    }
    ghostty_clipboard_complete_s complete = {
        .contents = value->contents,
        .contents_len = value->contents_len,
        .available = value->available,
        .available_len = value->available_len,
        .confirmed = true,
    };
    ghostty_surface_complete_clipboard_request(surface, &complete, request);
}

#endif
