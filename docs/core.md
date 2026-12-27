# uySKK core engine design

This document describes `uyskk-core`, the portable conversion engine. [design.md](design.md) covers the project as a whole.

The engine has no dependencies outside the standard library, does no I/O, and contains no OS-specific code. One engine instance serves one input context. Configuration and dictionaries are shared between instances.

## Public interface

```rust
impl Engine {
    pub fn new(config: Arc<Config>, dictionary: Arc<dyn Dictionary>) -> Self;
    pub fn would_consume(&self, key: &KeyEvent) -> bool;
    pub fn process_key(&mut self, key: &KeyEvent) -> ProcessResult;
    pub fn pastes(&self, key: &KeyEvent) -> bool;
    pub fn paste(&mut self, text: &str) -> ProcessResult;
    pub fn choose(&mut self, choice: Choice) -> ProcessResult;
    pub fn snapshot(&self) -> Snapshot<'_>;
    pub fn set_config(&mut self, config: Arc<Config>);
    pub fn set_mode(&mut self, mode: InputMode);
    pub fn reset(&mut self);
}
```

Results of one operation and the current state are separate.

- `ProcessResult` is what one key press caused: whether the key was consumed, the committed text, and a dictionary error if a lookup failed. A frontend inserts the committed text exactly once.
- `Snapshot` is the current state: the input mode, the preedit with the position of the caret in it, and the candidates while one is being selected, with the page that a candidate list shows and the labels of its rows. A frontend may take a snapshot at any time to redraw.

Committed text and a non-empty preedit can appear after the same key. Typing the next word while a candidate is selected commits the candidate and starts new input.

The engine cannot read a clipboard. `pastes` says that a key asks for one, and the frontend then calls `paste` with the text instead of `process_key`. A frontend that has no clipboard passes the key to `process_key`, which consumes it and does nothing.

`choose` acts on the page of the candidate list for whoever draws it, such as an application that lists the candidates itself. `Choice::Row` selects a row of the page, `Choice::Commit` commits the selected candidate as `Commit` does, `Choice::Cancel` returns to ▽ as `Cancel` does, and `Choice::NextPage` and `Choice::PreviousPage` turn the page as the functions of those names do. The result is consumed if the choice was taken. Without a page, or without that row on it, nothing happens.

`reset` discards everything uncommitted and produces no output. A frontend calls it when the OS ends the composition from outside. This is different from the SKK cancel command, which steps back one state.

## Key events

A `KeyEvent` is a `Key` and a set of modifiers (`shift`, `ctrl`, `alt`). The frontend translates OS key codes into this form.

- A character key is `Key::Char` holding the character after Shift, Caps Lock, and the keyboard layout have been applied. It never carries the `shift` modifier. `Shift + a` is `Char('A')`.
- `Ctrl + j` is `Char('j')` with `ctrl`, not a control character.
- Space is the named key `Key::Space`, so `Shift + Space` can be bound.
- Named keys keep the `shift` modifier.
- Characters are not limited to ASCII.

Tests and tools write key sequences as tokens separated by spaces.

| Token | Key |
| --- | --- |
| Any single character | `Key::Char` |
| `SPC` | Space |
| `RET` | Enter |
| `TAB` | Tab |
| `DEL` | Backspace |
| `ESC` | Escape |
| `Delete`, `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown` | The key of that name |
| `Henkan`, `Muhenkan` | The 変換 and 無変換 keys of a Japanese keyboard |
| `C-`, `A-` prefixes | Ctrl, Alt |
| `S-` prefix | Shift (named keys only) |

`DEL` means Backspace, as it does in Emacs and libskk.

## From key to state transition

```text
KeyEvent -> dispatch -> Command -> state transition -> ProcessResult
```

Dispatch decides what a key means in the current state. It reads the input mode, the conversion state, the pending romaji, the keymap, and the romaji table. It never looks up a dictionary and never changes state. `would_consume` and `process_key` share it, so they cannot disagree.

`would_consume` answers "would `process_key` do anything", not "is this an SKK key". A Windows frontend asks this question before it handles a key, and a key it declines may never be delivered. The engine therefore cannot commit text and let the same key through.

A command is either a keymap function or a text input. The state machine receives commands, never keys. Pasted text does not come from a key, so it has a call of its own instead of a command.

### Consumption rules

"Composing" below means that there is pending romaji, the conversion state is not normal, or a word is being registered.

| Input mode | Consumed |
| --- | --- |
| Any, registering | Every key. Keys without a meaning are ignored |
| Direct | Only keys bound to `Commit` or `HiraganaMode`, which switch to hiragana, and keys bound to `DirectMode` that type no text, which do nothing |
| Full-width ASCII | Printable ASCII characters, Space, keys bound to `Commit` or `HiraganaMode`, and other keys bound to `DirectMode` or `FullwidthAsciiMode` |
| Kana modes, composing | Every key. Keys without a meaning are ignored |
| Kana modes, not composing | Character keys without Ctrl or Alt, and keys bound to a mode change or `Commit` |

Direct mode leaves everything else to the application, including shortcuts, so that uySKK can stay selected as the keyboard.

### Resolution order in kana modes

1. If a page of the candidate list is shown and the key is a character that labels a row, it selects the candidate on that row. A label without a row on the page is ignored. On a page, `l` is a label and does not switch to direct mode.
2. If a reading is being completed and the key is bound to `Complete`, `NextCompletion`, or `PreviousCompletion`, it is that function. `.` and `,` move through the completions of an abbrev reading too.
3. If an abbrev reading is being composed and the key is a character, it is text input. `q`, `l`, and uppercase letters are literal characters there.
4. If the key is a character and appending it to the pending romaji continues a romaji rule, it is text input. `z` followed by `l` produces `→` instead of switching to direct mode.
5. If the key is bound to a function that applies in the current state, it is that function. A key bound to several functions is the one of them that applies.
6. If the key is a character, it is text input.
7. Space is text input while composing.
8. Otherwise the key is ignored while composing and passed through if not.

Functions apply as follows.

| Function | Default keys | Applies |
| --- | --- | --- |
| `ToggleKana` | `q` | Always |
| `ToggleHalfwidthKatakana` | `C-q` | Always |
| `HiraganaMode` | None | Always |
| `DirectMode` | `l` | Always |
| `FullwidthAsciiMode` | `L` | Always |
| `Commit` | `C-j` | Always |
| `Enter` | `RET`, `C-m` | While composing |
| `Cancel` | `C-g`, `ESC` | While composing |
| `Backspace` | `DEL`, `C-h` | While composing |
| `NextCandidate` | `SPC` | In ▽ and ▼ |
| `PreviousCandidate` | `x` | In ▼ |
| `PurgeCandidate` | `X` | In ▼ |
| `Paste` | `C-v` | While composing |
| `Abbrev` | `/` | In the normal state and ▼ |
| `Complete` | `TAB` | In ▽ without okurigana |
| `NextCompletion` | `.` | While completing |
| `PreviousCompletion` | `,`, `S-TAB` | While completing |
| `NextRow` | `Down` | In ▼ |
| `PreviousRow` | `Up` | In ▼ |
| `NextPage` | `PageDown`, `Right` | In ▼ |
| `PreviousPage` | `PageUp`, `Left` | In ▼ |
| `CursorBackward` | `Left`, `C-b` | In ▽ without okurigana |
| `CursorForward` | `Right`, `C-f` | In ▽ without okurigana |
| `CursorStart` | `Home`, `C-a` | In ▽ without okurigana |
| `CursorEnd` | `End`, `C-e` | In ▽ without okurigana |
| `Prefix` | `>` | In ▽ without okurigana, except an abbrev reading |
| `Suffix` | `>` | In ▼ |
| `StartReading` | `Q` | In the normal state and ▼ |
| `StickyShift` | None | Always, except in ▽ as described under "Sticky shift" |

`HiraganaMode` and `DirectMode` select a mode whatever the mode was, so that a key for each, such as `Henkan` and `Muhenkan`, can be pressed without knowing the mode. Pressed again, such a key does nothing and does not reach the application, unless it types text in the current mode, as `l` does. `HiraganaMode` does nothing in hiragana mode, even while composing. In full-width ASCII mode a key bound to `DirectMode` switches unless it is a character that the mode takes as text, as `l` is.

Written as text, a function has its name in snake case, such as `toggle_kana`. A keymap can take every key away from a function at once, which is how a configuration replaces the default keys.

A key can be bound to several functions when no two of them apply in the same conversion state: normal, ▽, or ▼. Functions that apply always or while composing apply in all three, and those that apply in ▽ or while completing apply in ▽ only. `Left` is `PreviousPage` in ▼ and `CursorBackward` in ▽. Binding a key to a function takes it from the functions that share a state with it and leaves it to the others.

### Conversion points

A text input carries a flag saying whether it marks a conversion point. The keymap holds a table from key character to romaji character for the keys that mark one. By default these are the uppercase letters except `L`, `Q`, and `X`, each mapped to its lowercase letter. The state machine never tests for uppercase itself.

## Input modes and conversion states

The input mode and the conversion state are independent.

- Input modes: hiragana, katakana, half-width katakana, full-width ASCII, direct.
- Conversion states: normal, composing a reading (▽), selecting a candidate (▼).
- Registrations: a stack of suspended conversions, each waiting for the word that is being typed for it.

A reading typed as romaji is stored in hiragana and rendered in the kana of the current input mode, so its dictionary key does not depend on the mode. An abbrev reading is stored as typed.

### Normal

Text input goes through the romaji converter and the result is committed. A conversion point starts ▽. Kana completed by that key becomes the start of the reading.

### Composing (▽)

- Text input extends the reading. Characters with no romaji rule are appended as they are.
- A conversion point after a non-empty reading starts the okurigana.
- `NextCandidate` flushes the pending romaji and looks up the reading. With candidates the state becomes ▼. Without candidates a registration starts. If the lookup fails the state stays ▽. It does nothing while the reading is empty or an okurigana is unfinished.
- With `commit_unique_candidate`, a lookup that finds exactly one candidate commits it at once and learns it, without ▼.
- Kana listed in `auto_start_conversion` start the conversion when they are typed at the end of a reading that has something before them, as `skk-auto-start-henkan` does in DDSKK. `K a n j i w o` looks up `かんじ` and shows `▼漢字を`. The kana follow the candidate like an okurigana but are not part of the key, and `Cancel` returns to `▽かんじを`. It does not apply once an okurigana has started, in an abbrev reading, or with the cursor before the end.
- `Commit` and `Enter` commit the reading as kana.
- `ToggleKana` commits the reading in the other kana. `ToggleHalfwidthKatakana` commits it in half-width katakana. The input mode does not change.
- `DirectMode` and `FullwidthAsciiMode` commit the reading and switch. So does `HiraganaMode` from another kana mode.
- `Cancel` discards the reading.
- `Backspace` removes the last romaji character, then the last okurigana character, then the reading character before the cursor. With nothing left it returns to normal.
- The cursor functions move the cursor in the reading, as described below.
- `Complete` starts a completion of the reading.
- `Prefix` converts the reading as a prefix.

### Cursor

The reading has a cursor, at its end unless a cursor function moves it. It stays at the end once the okurigana has started, so the cursor functions do not apply then.

- Text input and pasted text go in at the cursor, and pending romaji is shown there.
- A conversion point with the cursor before the end of the reading is ordinary text input, and starts no okurigana.
- `Backspace` removes the character before the cursor, and does nothing at the start of a reading that is not empty.
- A cursor function flushes the pending romaji before it moves. `CursorBackward` and `CursorForward` move by one character and stop at either end.
- Everything else acts on the whole reading wherever the cursor is: conversion, commit, and completion. The cursor is at the end again whenever the reading is set anew, after a completion, a return from ▼, or the end of a registration.

### Completion

`Complete` flushes the pending romaji and asks the dictionary for the readings that complete the reading. With some, the first replaces the reading. Without any, or while the reading is empty, nothing changes. If the request fails the reading stays as it is.

- The reading typed and its completions form a ring. `Complete` and `NextCompletion` move forward, and after the last completion the reading typed comes back. `PreviousCompletion` moves the other way.
- Every other key ends the completion and is handled as in ▽, with the reading that is shown. `SPC` converts it, and kana typed joins it. `.` and `,` are text input again from then on.
- An abbrev reading is completed by the readings that the dictionary holds for it, and stays literal.
- The snapshot has no completion list. The preedit shows the reading.

### Prefixes and suffixes

Prefixes and suffixes are dictionary entries whose reading ends or starts with `>`, as in DDSKK, such as `ちょう> /超/` and `>し /氏/`.

- `Prefix` flushes the pending romaji, appends `>` to the reading wherever the cursor is, and converts it as `NextCandidate` does. `C h o u >` shows `▼超`, and the next conversion point commits it as any text input does. On an empty reading it only makes the reading `>`.
- `Suffix` commits the candidate and starts ▽ with the reading `>`. `K a n e d a SPC > s i SPC` commits `金田` and shows `▼氏`.
- The `>` stays in the reading when ▼ returns to ▽ and in a registration, so a word that no dictionary has is registered as a prefix or a suffix.
- In an abbrev reading and in the normal state, `>` is a character.

### Sticky shift

`StickyShift` marks a conversion point for the key that follows it, as `skk-sticky-key` does in DDSKK, so that a reading starts without Shift. It has no default key. `sticky_shift = [";"]` makes `; k a n j i` the same as `K a n j i`.

- In the normal state and ▼ it works as `StartReading`, and shows `▽` at once.
- In ▽ with a reading and the cursor at its end, it flushes the pending romaji and starts an empty okurigana, shown as `▽かん*`. The next kana joins the okurigana and converts as if it had been typed at a conversion point. `; o k u ; r u` looks up `おく` with okurigana `る`, and `Backspace` takes the `*` away.
- Pressed again right after it starts ▽ or the okurigana, it takes back what it did and the key is typed as an ordinary key. `; ;` commits `；` in hiragana mode, and `; o k u ; ;` shows `▽おく；`.
- It does not apply in an abbrev reading, with the cursor before the end, or once an okurigana has kana or pending romaji. The key is then whatever else it is, a character for `;`.

### Starting a reading

`StartReading` starts ▽ with an empty reading, as `Q` does in DDSKK, for a reading that does not begin with a conversion point. It first flushes the pending romaji, or commits the candidate in ▼. `Q 1 2 k a i` shows `▽12かい`, which numeric conversion looks up. In ▽ it does not apply, so `Q` joins the reading.

### Abbrev

`Abbrev` starts ▽ with an empty reading that is typed literally, to look up words such as `skk`. It first flushes the pending romaji, or commits the candidate in ▼. In a kana ▽ it does not apply, so `/` joins the reading.

- Characters join the reading without romaji conversion. None of them marks a conversion point, so there is no okurigana.
- `ToggleHalfwidthKatakana` commits the reading in full-width ASCII, as in DDSKK. `ToggleKana` changes only kana, so it commits an ASCII reading as it is when it is bound to a key that is not a character.
- Everything else works as in ▽. The reading is still literal after a return from ▼ or from a registration.

### Okurigana

The okurigana starts at a conversion point.

- If the key completes a kana, that kana is the okurigana and conversion starts at once. `K a I` looks up `か` with okurigana `い`.
- If romaji remains pending, kana produced by the key joins the reading and the okurigana starts empty. `K a n J` shows `▽かん*j`.
- Kana typed after that joins the okurigana. Conversion starts when the okurigana is not empty and no romaji is pending. `T u k a T t e` looks up `つか` with okurigana `って`, and `F u N d a` looks up `ふ` with okurigana `んだ`.

The okurigana consonant comes from the okurigana kana, not from the keys typed, so that it matches the keys of existing SKK dictionaries. It follows DDSKK.

- The first kana decides it. `ち` gives `t`, `じ` gives `j`, `ふ` gives `h`, `ん` gives `n`, and a vowel gives itself. `M a C h i` looks up `ま` with consonant `t`.
- A `っ` followed by another kana takes the consonant of that kana.
- If that character is not a hiragana from `ぁ` to `ん`, the consonant is the key typed at the conversion point, or the first key typed after a sticky shift. `K a K .` looks up `か` with consonant `k` and okurigana `。`.

If the lookup finds nothing, a registration starts for the reading and its okurigana. If the lookup fails, the okurigana joins the reading and the state stays ▽.

Lookup happens with the okurigana typed at that moment. Kana typed later is ordinary input and never changes the candidates.

### Selecting (▼)

- `NextCandidate` moves forward. Once a page of the candidate list is shown, it acts as `NextPage`, as in DDSKK. After the last candidate or the last page it starts a registration.
- `PreviousCandidate` moves back. At the first candidate it returns to ▽. On a page it acts as `PreviousPage`, and returns to ▽ if no candidate comes before the list.
- `NextRow` and `PreviousRow` move by one candidate, on a page or before the list, and stop at the first and the last candidate.
- `NextPage` moves to the first candidate of the next page, or of the first page while no page is shown. It stops at the last page.
- `PreviousPage` moves to the first candidate of the previous page. On the first page it moves to the last candidate before the list.
- A label commits the candidate on its row with its okurigana.
- `Cancel` returns to ▽. The okurigana joins the reading, or is dropped with `delete_okuri_on_cancel`. `PreviousCandidate` at the first candidate always keeps it.
- `Commit` and `Enter` commit the candidate with its okurigana.
- Every commit of a candidate tells the dictionary to learn it for the key that was looked up. A failure is reported with the result and does not stop the commit. Leaving ▼ without a commit learns nothing.
- A frontend turns learning off with `set_learning` where what is typed is private. The engine then converts as usual and tells the dictionary nothing: a commit learns nothing, a registered word is committed without being learned, and `Y` after `PurgeCandidate` forgets nothing.
- `Backspace` commits the candidate without its last character. With `backspace_in_selection` set to `Previous` it acts as `PreviousCandidate` instead.
- `PurgeCandidate` asks whether to delete the candidate, showing `[削除?(Y/n)]` after it. `Y` tells the dictionary to forget it and returns to ▽ with the okurigana joined. Any other key returns to ▼ and does nothing else. A candidate that another dictionary also offers comes back at the next lookup, without the place that learning gave it.
- A mode change commits the candidate and switches.
- `Suffix` commits the candidate and starts a suffix, as described under "Prefixes and suffixes".
- Text input commits the candidate and is then handled as in the normal state.

### Pasting

`Paste` applies while composing, so that the application keeps its own paste otherwise. The pasted text loses its control characters, line breaks included, and a text that is empty after that changes nothing.

- In ▽ the pending romaji is flushed and the text joins the reading as it is. It is ignored once an okurigana has started.
- In ▼ the candidate is committed and the text follows it.
- In the normal state the text is committed. Inside a registration this adds it to the word.
- The question of `PurgeCandidate` takes the key as an answer other than `Y`.

### Registering

A registration suspends the conversion that had no candidate to offer and starts a normal state inside it. The word is typed there with everything the engine can do, including conversions and further registrations. Text that would be committed joins the word instead of going to the application.

- The preedit shows each registration as `[登録:reading]` followed by its word, the outermost first, and then the conversion in progress. An okurigana follows the reading after `*`. A reading with numbers shows each run of ASCII digits as `#`, as DDSKK and CorvusSKK do, since that is the reading the word is registered for: `Q d a i 1 0 0 SPC` shows `[登録:だい#]`.
- While nothing is being composed, `Enter` registers the word. The dictionary learns it for the key of the suspended conversion, and the word is committed with the okurigana, to the registration outside or to the application.
- For a reading with numbers, the engine then looks up the key again and commits the candidate that the word generated, if there is one. A word registered as `第#3` for `だい100` commits `第百`.
- `Enter` does nothing while the word starts or ends with whitespace and has other characters, so that such a word is never learned. `Backspace` can remove what is at the end.
- `Enter` with a word that has nothing but whitespace and `Cancel` end the registration without a word, so that a blank word is never learned either. An unknown reading returns to ▽ with its okurigana joined, and a candidate list returns to ▼ where it was.
- `Backspace` removes the last character of the word.
- The input mode can change inside. Direct mode takes printable ASCII characters and Space as text there, and the keys above keep working. The input mode from before the registration returns when it ends.
- A reset drops every registration.

## Romaji conversion

Conversion is table-driven. A rule has an input, an output in hiragana, and a next state that stays pending after the rule fires. `tt` outputs `っ` and leaves `t` pending.

For each character, with the pending romaji followed by the character as the candidate:

1. If the candidate is a proper prefix of a rule input, it becomes the pending romaji.
2. Otherwise, if it is a rule input, the rule fires.
3. Otherwise, the pending romaji is flushed and the character is tried again alone. A character that starts no rule is output unchanged.

Flushing outputs the rule for the pending romaji if there is one and drops it otherwise. `n` becomes `ん` and `k` disappears.

A rule can be added, replaced by another with the same input, or removed. A removed rule takes with it the prefixes that no other rule has.

Katakana and half-width katakana are derived from the hiragana output. `vu` outputs `ゔ`. Dictionaries that spell it `う゛` are normalized by the dictionary layer.

## Dictionary boundary

```rust
pub trait Dictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError>;

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        Ok(())
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        Ok(())
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        Ok(Vec::new())
    }
}

pub struct LookupKey<'a> {
    pub stem: &'a str,
    pub okuri: Option<Okuri<'a>>,
    pub numbers: &'a [&'a str],
}

pub struct Candidate {
    pub text: String,
    pub annotation: Option<String>,
    pub source: Option<String>,
}

pub struct Okuri<'a> {
    pub consonant: char,
    pub kana: &'a str,
}
```

- `uyskk-core` owns the trait. Dictionary crates implement it.
- `numbers` are the numbers that the `#` of the stem stand for, which only numeric conversion fills in when it looks up the entries with `#`. They reach the Lua code of a dictionary. A key that the engine or a frontend makes has none.
- The call is synchronous and returns owned candidates, so an implementation may forward the call to another process.
- An empty list means the word is unknown. An error means the lookup failed. Dictionary registration starts only for the former.
- `learn` tells the dictionary that the user chose a candidate for a key, and `forget` that the user wants it gone. A dictionary that cannot learn ignores both, which is the default. `Arc` of a dictionary is a dictionary, so one can be shared with whatever saves it.
- `complete` returns the readings without okurigana that are longer than the prefix and start with it, in the order to offer them. A dictionary that cannot complete returns none, which is the default. Among the dictionaries uySKK reads, only the personal dictionary completes.
- The engine receives final candidates. Okurigana filtering, code evaluation, numeric conversion, and deduplication happen behind the trait.
- A candidate that a dictionary generated from an entry carries the text of the entry as `source`. The engine passes the candidate back as it is to `learn` and `forget`, and the dictionary keeps the entry instead of the text, so that `#1回` is learned rather than `１２回`. A registered word is its own source. A candidate that Lua code generated carries the `(lua …)` call as its source, and is neither learned nor forgotten.
- `MemoryDictionary` is a small implementation for tests and tools. Its keys are in SKK style, the stem followed by the okurigana consonant. It completes from all of its keys without okurigana.

## Configuration data

`Config` holds the romaji table, the keymap, the candidate list, and the behavior. All are data with built-in defaults. Loading them from files is outside the core. A keymap and a romaji table can also start empty and list what they hold, which is how a configuration is carried from one process to another.

`set_config` replaces the configuration at any time. The state is kept and is read against the new configuration from then on, so a page of candidates can change under a selection.

The candidate list says how a frontend lists candidates, because labels and pages are meaningful only against the rows on screen.

| Field | Default | Meaning |
| --- | --- | --- |
| `inline` | 4 | The number of candidates shown one at a time before the list |
| `page_size` | 7 | The number of rows on a page |
| `labels` | `asdfjkl`, `1234567` | Label sets. The character at a position in any set selects the row at that position. The first set is the one shown |

Pages are fixed. The first starts at the candidate after the inline ones, whichever candidate is selected.

The behavior is a set of switches, each read at the transition it affects. The defaults are the behavior described in this document.

| Field | Default | Meaning |
| --- | --- | --- |
| `auto_start_conversion` | None | Kana that start the conversion of the reading before them |
| `commit_unique_candidate` | Off | Commit the candidate of a lookup that finds exactly one |
| `backspace_in_selection` | `Commit` | What `Backspace` does in ▼: `Commit` the candidate without its last character, or go to the `Previous` candidate |
| `delete_okuri_on_cancel` | Off | Drop the okurigana when `Cancel` returns from ▼ to ▽ |

CorvusSKK's behavior settings are the list to choose further switches from.

## Text positions

Positions inside text are UTF-8 byte offsets on character boundaries. Frontends convert them to UTF-16.

`Preedit::cursor` is the position of the caret in the text that the preedit displays. It is the cursor of the reading in ▽ and the end of the text otherwise.

## Behavior baseline

Default behavior follows DDSKK's defaults, with these exceptions.

- `Enter` while composing commits and does not insert a newline, as CorvusSKK does. See "From key to state transition" for why.
- Other DDSKK commands outside the first scope are ordinary characters for now.

## Testing

Tests feed key sequences to the engine without a frontend.

- Table rows give the starting input mode, the key sequence, the expected preedit, the expected committed text, and the final input mode.
- The preedit is rendered as one string: `▽` and `▼` mark the state, `*` marks the start of okurigana in ▽, and pending romaji follows at the cursor. Registrations come first, as `[登録:reading]` and the word.
- Step tables check the preedit and the committed text after every key.
- A pseudo-random key sequence checks that `would_consume` agrees with `process_key`, that unconsumed keys change nothing, and that nothing panics.

`uyskk-repl` in `tools/` reads key sequences from standard input, one line at a time, and prints the input mode, the committed text, the preedit, the candidates, the selected annotation if present, and the keys passed through. A token of the form `paste:TEXT` pastes the text. State carries over between lines. It uses a small built-in dictionary when no files are specified.

```sh
cargo run -p uyskk-repl -- --dict SKK-JISYO.L --encoding shift_jis --lua extra.lua --dict personal.dic
```

Each `--encoding` and `--lua` applies only to the immediately following `--dict`. A Lua file that cannot be loaded stops startup, and a call that fails is reported on standard error. Otherwise the loader checks for a BOM, then a first-line declaration such as `;; -*- coding: euc-jp -*-`, then tries UTF-8 and finally EUC-JP. Encoding names are the labels of the Encoding Standard, plus `euc-jis-2004` and `euc-jisx0213` for JIS X 0213 dictionaries. Those two are never detected automatically. `crates/uyskk-dictionary/scripts/generate_jisx0213.py` generates their table, `src/decode/jisx0213.rs` in the same crate. The table follows the JIS mappings, so six JIS X 0208 symbols such as `〜` decode differently from EUC-JP, which follows Windows. Unknown encodings and decoding failures stop startup. Malformed entries produce warnings with file names and line numbers.

Later files take priority. Within a file, matching okurigana blocks come first, followed by ordinary candidates in file order and then the blocks for other okurigana. The first occurrence of each candidate text that has an annotation determines its annotation. The reader decodes literal `concat` strings in candidates and annotations without running Lisp, and leaves out a candidate or an annotation that reads as a Lisp call, `(` followed by a lowercase symbol that contains `-` or takes arguments. A `(lua …)` call with a function name and string arguments is the exception in a candidate, and runs when the dictionary has Lua code. Other parenthesized text, such as `(株)`, is kept as written. Text written back that would read otherwise becomes a `concat` string.

## Outside the first scope

The first implementation covers the five input modes, conversion with and without okurigana, completion of readings, cursor movement in ▽, prefixes and suffixes, sticky shift, candidate movement and selection by label, learning, registration, commit, cancel, and reset. The following are left for later and are not stubbed.

| Feature | How it will fit |
| --- | --- |
| Narrowing and a completion list | Sub-states of ▽, with a completion list in the snapshot |
| Reconversion | A command that carries text, as pasting does |
| Deferred romaji rules for kana keyboards | A flag on a romaji rule |
