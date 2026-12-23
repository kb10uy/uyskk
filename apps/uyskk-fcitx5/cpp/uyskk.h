// What `src/lib.rs` exports to the addon.

#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

struct UyskkShelf;
struct UyskkSession;

// UTF-8 owned by the session, valid until the next call with that session.
struct UyskkText {
    const char *data;
    size_t length;

    std::string string() const { return {data, length}; }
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
void uyskk_session_reset(UyskkSession *session);
// The text that the last key committed.
UyskkText uyskk_session_committed(const UyskkSession *session);
UyskkText uyskk_session_preedit(const UyskkSession *session);
}
