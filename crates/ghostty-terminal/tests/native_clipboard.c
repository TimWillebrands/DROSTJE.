#include <assert.h>
#include <stdlib.h>
#include <string.h>
#include "../vendor/ghostty/include/ghostty.h"
#include "../shim/native_clipboard.h"

static int completions;
static int denials;
static bool allow;
static int operation_seen;
static const char *expected;
static bool expect_contents;
static bool expect_listing;

void ghostty_surface_complete_clipboard_request(ghostty_surface_t surface, const ghostty_clipboard_complete_s *value, void *request) {
    assert(surface != NULL && request != NULL);
    assert(value->contents_len == (expect_contents ? 1 : 0));
    assert(value->available_len == (expect_listing ? 1 : 0));
    if (expect_contents) {
        assert(value->contents[0].len == strlen(expected));
        assert(memcmp(value->contents[0].data, expected, strlen(expected)) == 0);
    }
    completions++;
}

void ghostty_surface_deny_clipboard_request(ghostty_surface_t surface, void *request) {
    assert(surface != NULL && request != NULL);
    denials++;
}

static bool approve(void *userdata, int operation, const char *text) {
    assert(userdata != NULL);
    assert(strcmp(text, expected) == 0);
    operation_seen = operation;
    return allow;
}

int main(void) {
    const char bytes[] = {'h', 'i', 'x'};
    ghostty_clipboard_content_s content = {.mime = "text/plain", .data = bytes, .len = 2};
    char *copy = gpui_ghostty_clipboard_text(&content);
    assert(copy != NULL && strcmp(copy, "hi") == 0);
    free(copy);
    content.data = "a\0b";
    content.len = 3;
    assert(gpui_ghostty_clipboard_text(&content) == NULL);
    content.data = bytes;
    content.len = SIZE_MAX;
    assert(gpui_ghostty_clipboard_text(&content) == NULL);
    content.len = 2;
    const char *mimes[] = {"image/png", "text/plain"};
    assert(gpui_ghostty_clipboard_wants_text(mimes, 2));
    assert(!gpui_ghostty_clipboard_wants_text(mimes, 1));
    assert(!gpui_ghostty_clipboard_wants_text(NULL, 0));
    expected = "hi";
    expect_contents = true;
    gpui_ghostty_complete_text((void *)1, expected, (void *)2, true, false);
    expect_contents = false;
    expect_listing = true;
    gpui_ghostty_complete_text((void *)1, expected, (void *)2, false, true);
    ghostty_clipboard_confirm_s confirm = {.contents = &content, .contents_len = 1};
    allow = false;
    gpui_ghostty_confirm_clipboard((void *)1, &confirm, (void *)2, GHOSTTY_CLIPBOARD_REQUEST_PASTE, approve, (void *)3);
    assert(denials == 1 && completions == 2 && operation_seen == 0);
    allow = true;
    expect_contents = true;
    expect_listing = false;
    gpui_ghostty_confirm_clipboard((void *)1, &confirm, (void *)2, GHOSTTY_CLIPBOARD_REQUEST_KITTY_READ, approve, (void *)3);
    assert(denials == 1 && completions == 3 && operation_seen == 1);
    gpui_ghostty_confirm_clipboard((void *)1, &confirm, (void *)2, GHOSTTY_CLIPBOARD_REQUEST_KITTY_WRITE, approve, (void *)3);
    assert(completions == 4 && operation_seen == 2);
    return 0;
}
