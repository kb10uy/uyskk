// What `src/lib.rs` exports to the addon.

#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

struct UyskkShelf;
struct UyskkSession;

// UTF-8, valid until the next call that changes the session it came from.
struct UyskkText {
    const char *data;
    size_t length;

    std::string string() const { return {data, length}; }
};

// The page of the candidate list to show, without rows if there is none.
struct UyskkPage {
    size_t count;
    size_t selected;
    bool hasPrevious;
    bool hasNext;
    UyskkText position;
};

struct UyskkRow {
    UyskkText label;
    UyskkText text;
    UyskkText annotation;
};

extern "C" {
// Null if the shelf cannot be opened.
UyskkShelf *uyskk_shelf_open();
void uyskk_shelf_save(const UyskkShelf *shelf);
void uyskk_shelf_free(UyskkShelf *shelf);

// A session is the engine of one input context. It may outlive the shelf.
UyskkSession *uyskk_session_new(const UyskkShelf *shelf);
void uyskk_session_free(UyskkSession *session);
// Returns whether the key was consumed.
bool uyskk_session_key(UyskkSession *session, uint32_t sym, uint32_t unicode, uint32_t states);
// Whether the key asks for a paste of the clipboard, which then takes the place of the key.
bool uyskk_session_pastes(UyskkSession *session, uint32_t sym, uint32_t unicode, uint32_t states);
// Returns whether the paste was consumed. `data` is not null, even for an empty text.
bool uyskk_session_paste(UyskkSession *session, const char *data, size_t length);
// Commit the candidate on a row of the page, and turn the page. Both return whether anything was done.
bool uyskk_session_select(UyskkSession *session, size_t row);
bool uyskk_session_turn_page(UyskkSession *session, bool forward);
void uyskk_session_reset(UyskkSession *session);
// The text that the last key or selection committed.
UyskkText uyskk_session_committed(const UyskkSession *session);
UyskkText uyskk_session_preedit(const UyskkSession *session);
size_t uyskk_session_cursor(const UyskkSession *session);
// Reads the configuration again for all sessions. The outcome is the notice of this one.
void uyskk_session_reload(UyskkSession *session);
void uyskk_session_update(UyskkSession *session);
// An error or an outcome to show for a while. The next key that the engine knows dismisses it.
UyskkText uyskk_session_notice(const UyskkSession *session);
void uyskk_session_dismiss_notice(UyskkSession *session);
UyskkPage uyskk_session_page(const UyskkSession *session);
UyskkRow uyskk_session_row(const UyskkSession *session, size_t row);

// Input modes are numbered from zero in the order of the menu.
size_t uyskk_mode_count();
UyskkText uyskk_mode_glyph(size_t mode);
UyskkText uyskk_mode_name(size_t mode);
size_t uyskk_session_mode(const UyskkSession *session);
// Discards what is being composed.
void uyskk_session_set_mode(UyskkSession *session, size_t mode);
void uyskk_session_set_learning(UyskkSession *session, bool learning);
}
