# uySKK design

uySKK is an SKK-style Japanese input method editor (IME). Our first goal is to make it practical for everyday use on Windows while keeping the conversion engine portable.

## Conversion engine and frontends

Following the example of libskk and fcitx5-skk, each platform will have its own frontend backed by a shared Rust library.

- The engine tracks input modes, converts romaji to kana, builds dictionary lookup keys, searches dictionaries, and manages candidate selection.
- Each frontend receives key events from the OS, displays preedit text and candidates, and commits text to the active application.

On Windows, users should be able to switch between kana and direct ASCII input within uySKK while keeping uySKK selected as their keyboard.

## Configuration

uySKK will store settings in TOML under `$XDG_CONFIG_HOME/uySKK/` on all platforms, including Windows.

## Lua extensions

### Lua in dictionary entries

Inspired by DDSKK's use of Lisp in dictionaries, uySKK will let dictionary authors embed Lua directly in entries. During conversion, the engine will evaluate Lua in a matching entry to generate a candidate. For example, an entry for “today” could produce the current date without requiring the user to install a separate hook.

The entry syntax, evaluation timing, and rules for which dictionaries may run code are still open.

### Hooks and customization

Users will also be able to extend uySKK through Lua scripts. Possible extension points include key bindings, romaji conversion tables, input event hooks, candidate generation and filtering, and custom commands. The Lua API and the points at which hooks run are still open.

## Dictionaries

uySKK will read and write UTF-8 dictionaries natively. Local dictionaries take priority. Support for the skkserv protocol is a lower priority.

We aim to preserve compatibility with existing SKK dictionaries while adding per-candidate restrictions on okurigana (kana that follow the kanji stem). When several candidates share a lookup key, the engine should filter them according to the okurigana the user typed. The syntax and matching rules are still open.

## Proposed implementation

The crate boundaries, file names, and development sequence below are tentative.

### Workspace layout

| Crate | Responsibilities |
| --- | --- |
| `uyskk-core` | Input state, romaji conversion, and SKK conversion |
| `uyskk-dictionary` | Dictionary I/O, lookup, learning, and okurigana restrictions |
| `uyskk-lua` | Lua runtime, evaluation of embedded dictionary code, and extension APIs |
| `uyskk-windows` | Windows Text Services Framework (TSF) integration and candidate window |
| `uyskk-skkserv` | Optional skkserv protocol support |

### Input state and testing

Track the input mode (hiragana, katakana, half-width katakana, full-width alphanumeric, or direct ASCII) separately from the conversion state (normal input, composing a lookup key, selecting a candidate, or registering a dictionary entry).

Tests should feed key sequences directly to the engine and verify state transitions, preedit text, and committed text without starting a frontend.

### Configuration files

If `XDG_CONFIG_HOME` is unset, use `~/.config/uySKK/` on all platforms, including Windows.

| Path relative to the configuration directory | Purpose |
| --- | --- |
| `config.toml` | Basic settings |
| `init.lua` | Lua extension initialization |
| `lua/` | User-defined Lua modules |

Store personal dictionaries and learning data separately from configuration. Their locations are still open.

### Development sequence

1. Build the portable engine and test it with key sequences.
2. Load UTF-8 SKK dictionaries and look up candidates.
3. Implement the Windows frontend and verify conversion and mode switching, including direct ASCII input.
4. Support personal dictionary registration and learning.
5. Implement Lua evaluation in dictionary entries and the Lua extension API.
6. Define and implement the syntax and matching rules for okurigana restrictions.
