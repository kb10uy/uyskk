use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use mlua::{Error, Function, HookTriggers, Lua, LuaOptions, StdLib, Table, Value, Variadic, VmState, chunk::ChunkMode};
use uyskk_core::{Candidate, LookupKey};
use uyskk_dictionary::Code;

const LOADING: Duration = Duration::from_secs(1);
const CALLING: Duration = Duration::from_millis(100);
const MEMORY: usize = 16 << 20;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The functions that the Lua chunk of a dictionary returns, in a Lua state of its own.
pub struct LuaCode {
    name: String,
    lua: Lua,
    functions: Table,
    deadline: Arc<Mutex<Instant>>,
    running: Mutex<()>,
    warn: fn(String),
}

impl LuaCode {
    /// Run the chunk, which returns a table of functions.
    pub fn load(path: &Path, warn: fn(String)) -> mlua::Result<Self> {
        let libraries = StdLib::COROUTINE | StdLib::MATH | StdLib::OS | StdLib::STRING | StdLib::TABLE | StdLib::UTF8;
        let lua = Lua::new_with(libraries, LuaOptions::default())?;
        sandbox(&lua)?;
        let deadline = Arc::new(Mutex::new(Instant::now()));
        limit(&lua, &deadline, LOADING)?;
        lua.set_memory_limit(MEMORY)?;
        let functions = lua.load(path).set_mode(ChunkMode::Text).eval()?;
        Ok(Self {
            name: path.display().to_string(),
            lua,
            functions,
            deadline,
            running: Mutex::default(),
            warn,
        })
    }

    fn run(&self, function: &str, arguments: &[String], key: &LookupKey<'_>) -> mlua::Result<Vec<Candidate>> {
        let _running = lock(&self.running);
        limit(&self.lua, &self.deadline, CALLING)?;
        let callee: Function = self.functions.raw_get(function)?;
        let context = self.lua.create_table()?;
        context.raw_set("reading", key.stem)?;
        context.raw_set("okuri", key.okuri.map(|okuri| okuri.kana))?;
        context.raw_set("numbers", key.numbers)?;
        let arguments: Variadic<&str> = arguments.iter().map(String::as_str).collect();
        let value = callee.call((context, arguments))?;
        let mut candidates = match value {
            Value::Nil => Vec::new(),
            Value::Table(table) if table.raw_get::<Value>("text")?.is_nil() => (1..=table.raw_len())
                .map(|index| candidate(table.raw_get(index)?))
                .collect::<mlua::Result<_>>()?,
            value => vec![candidate(value)?],
        };
        candidates.retain(|candidate| !candidate.text.is_empty());
        Ok(candidates)
    }
}

fn limit(lua: &Lua, deadline: &Arc<Mutex<Instant>>, duration: Duration) -> mlua::Result<()> {
    *lock(deadline) = Instant::now() + duration;
    check(lua, Arc::clone(deadline), 1000)
}

fn check(lua: &Lua, deadline: Arc<Mutex<Instant>>, instructions: u32) -> mlua::Result<()> {
    let triggers = HookTriggers::new().every_nth_instruction(instructions);
    lua.set_global_hook(triggers, move |lua, _| {
        if Instant::now() > *lock(&deadline) {
            if instructions > 1 {
                check(lua, Arc::clone(&deadline), 1)?;
            }
            return Err(Error::runtime("time limit exceeded"));
        }
        Ok(VmState::Continue)
    })
}

fn candidate(value: Value) -> mlua::Result<Candidate> {
    match value {
        Value::String(text) => Ok(Candidate::new(text.to_str()?.to_owned())),
        Value::Table(table) => Ok(Candidate {
            annotation: table
                .raw_get::<Option<String>>("annotation")?
                .filter(|annotation| !annotation.is_empty()),
            ..Candidate::new(table.raw_get::<String>("text")?)
        }),
        value => Err(Error::runtime(format!("a candidate cannot be {}", value.type_name()))),
    }
}

fn sandbox(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for name in ["collectgarbage", "dofile", "load", "loadfile", "print"] {
        globals.raw_set(name, Value::Nil)?;
    }
    let os: Table = globals.raw_get("os")?;
    let kept = lua.create_table()?;
    for name in ["clock", "date", "difftime", "time"] {
        kept.raw_set(name, os.raw_get::<Value>(name)?)?;
    }
    globals.raw_set("os", kept)
}

impl Code for LuaCode {
    fn call(&self, function: &str, arguments: &[String], key: &LookupKey<'_>) -> Vec<Candidate> {
        self.run(function, arguments, key).unwrap_or_else(|error| {
            (self.warn)(format!("{}: {function}: {error}", self.name));
            Vec::new()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf, process, sync::Arc};

    use uyskk_core::Dictionary;
    use uyskk_dictionary::{DictionaryStack, Numeric, PersonalDictionary, SkkDictionary};

    use super::*;

    const CHUNK: &str = r##"
        local hidden = function() return "hidden" end
        return {
            context = function(context, ...)
                return { context.reading, context.okuri or "none", table.concat({ ... }, ",") }
            end,
            annotated = function()
                return { { text = "a", annotation = "first" }, "b", { text = "c", annotation = "" }, "" }
            end,
            one = function() return { text = "one", annotation = "single" } end,
            none = function() return nil end,
            year = function() return "#3年" end,
            sandbox = function()
                return tostring(io) .. tostring(load) .. tostring(os.getenv) .. tostring(require) .. type(os.date)
            end,
            loop = function() while true do end end,
            nested = function() coroutine.wrap(function() while true do end end)() end,
            caught = function() while true do pcall(function() while true do end end) end end,
            recursive = function()
                local function again() while true do pcall(again) end end
                again()
            end,
            memory = function() return string.rep("x", 32 << 20) end,
            number = function() return 1 end,
            numbers = function(context) return #context.numbers .. ":" .. table.concat(context.numbers, "+") end,
        }
    "##;

    fn chunk(name: &str, text: &str) -> PathBuf {
        let path = env::temp_dir().join(format!("uyskk-lua-test-{}-{name}.lua", process::id()));
        fs::write(&path, text).unwrap();
        path
    }

    fn code(name: &str) -> LuaCode {
        let path = chunk(name, CHUNK);
        let code = LuaCode::load(&path, |_| {}).unwrap();
        fs::remove_file(path).unwrap();
        code
    }

    fn key(stem: &str) -> LookupKey<'_> {
        LookupKey::okuri_nasi(stem)
    }

    fn texts(candidates: Vec<Candidate>) -> Vec<String> {
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn functions_receive_the_reading_the_okurigana_and_the_arguments() {
        let code = code("context");
        let arguments = ["x".to_owned(), "y".to_owned()];
        assert_eq!(
            texts(code.call("context", &arguments, &key("きょう"))),
            ["きょう", "none", "x,y"]
        );
        let okuri = LookupKey::okuri_ari("おお", 'k', "き");
        assert_eq!(texts(code.call("context", &[], &okuri)), ["おお", "き"]);
    }

    #[test]
    fn functions_receive_the_numbers_of_a_reading_that_has_them() {
        let mut dictionary = SkkDictionary::parse("#d# /(lua numbers)/\n", |_, e| panic!("{e}"));
        dictionary.set_code(code("numbers"));
        let dictionary = Numeric(dictionary);
        assert_eq!(texts(dictionary.lookup(&key("2d06")).unwrap()), ["2:2+06"]);
        assert_eq!(texts(dictionary.lookup(&key("#d#")).unwrap()), ["0:"]);
    }

    #[test]
    fn functions_return_strings_candidates_lists_or_nothing() {
        let code = code("results");
        let annotated: Vec<_> = code
            .call("annotated", &[], &key("x"))
            .into_iter()
            .map(|candidate| (candidate.text, candidate.annotation))
            .collect();
        let expected = [("a", Some("first")), ("b", None), ("c", None)];
        assert_eq!(
            annotated,
            expected.map(|(text, annotation)| (text.to_owned(), annotation.map(str::to_owned)))
        );
        assert_eq!(
            code.call("one", &[], &key("x"))[0].annotation.as_deref(),
            Some("single")
        );
        assert!(code.call("none", &[], &key("x")).is_empty());
        assert!(code.call("number", &[], &key("x")).is_empty());
        assert!(code.call("missing", &[], &key("x")).is_empty());
    }

    #[test]
    fn the_sandbox_offers_no_files_processes_or_loaders() {
        let code = code("sandbox");
        assert_eq!(texts(code.call("sandbox", &[], &key("x"))), ["nilnilnilnilfunction"]);
    }

    #[test]
    fn code_that_runs_too_long_or_takes_too_much_memory_is_stopped() {
        let code = code("limits");
        for function in ["loop", "nested", "caught", "recursive", "memory"] {
            let started = Instant::now();
            assert!(code.call(function, &[], &key("x")).is_empty(), "{function}");
            assert!(started.elapsed() < Duration::from_secs(1), "{function}");
            assert_eq!(texts(code.call("one", &[], &key("x"))), ["one"], "after {function}");
        }
    }

    #[test]
    fn a_chunk_that_does_not_return_a_table_or_does_not_end_is_refused() {
        for (name, text) in [
            ("value", "return 1"),
            ("syntax", "return {"),
            ("endless", "while true do end"),
        ] {
            let path = chunk(name, text);
            assert!(LuaCode::load(&path, |_| {}).is_err(), "{name}");
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn dictionaries_run_their_calls_and_never_learn_what_they_generate() {
        let text = concat!(
            "きょう /今日/(lua one);entry/(lua annotated);entry/(lua missing)/\n",
            "#ねん /(lua year);year/\n",
        );
        let mut dictionary = SkkDictionary::parse(text, |_, e| panic!("{e}"));
        let plain = SkkDictionary::parse(text, |_, e| panic!("{e}"));
        dictionary.set_code(code("dictionary"));
        let personal = Arc::new(PersonalDictionary::default());
        let mut stack = DictionaryStack::default();
        stack.push(dictionary);
        stack.push(Arc::clone(&personal));
        let stack = Numeric(stack);

        let candidates = stack.lookup(&key("きょう")).unwrap();
        let annotated: Vec<_> = candidates
            .iter()
            .map(|candidate| (candidate.text.as_str(), candidate.annotation.as_deref()))
            .collect();
        let expected = [
            ("今日", None),
            ("one", Some("single")),
            ("a", Some("first")),
            ("b", Some("entry")),
            ("c", Some("entry")),
        ];
        assert_eq!(annotated, expected);
        assert_eq!(texts(plain.lookup(&key("きょう")).unwrap()), ["今日"]);

        let years = stack.lookup(&key("2026ねん")).unwrap();
        assert_eq!(texts(years.clone()), ["二千二十六年"]);
        for candidate in candidates.iter().chain(&years) {
            stack.learn(&key("きょう"), candidate).unwrap();
            stack.forget(&key("きょう"), candidate).unwrap();
        }
        stack.learn(&key("きょう"), &candidates[0]).unwrap();
        assert_eq!(texts(personal.lookup(&key("きょう")).unwrap()), ["今日"]);
        assert!(personal.lookup(&key("#ねん")).unwrap().is_empty());
    }

    #[test]
    fn the_utility_dictionary_answers_every_reading_it_lists() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dictionaries");
        let text = fs::read_to_string(directory.join("SKK-JISYO.luautil")).unwrap();
        let mut dictionary = SkkDictionary::parse(&text, |_, e| panic!("{e}"));
        let code = LuaCode::load(&directory.join("SKK-JISYO.luautil.lua"), |warning| panic!("{warning}"));
        dictionary.set_code(code.unwrap());
        let dictionary = Numeric(dictionary);
        for line in text.lines().filter(|line| !line.starts_with(";;")) {
            let reading = line.split(' ').next().unwrap().replace('#', "0");
            assert!(!dictionary.lookup(&key(&reading)).unwrap().is_empty(), "{reading}");
        }
        assert_eq!(dictionary.lookup(&key("today")).unwrap().len(), 7);
        let epoch = texts(dictionary.lookup(&key("ununix0")).unwrap());
        assert_eq!(epoch[1], "1970-01-01T00:00:00Z");
        let late = texts(dictionary.lookup(&key("ununix1798105565")).unwrap());
        assert_eq!(late[1], "2026-12-24T09:46:05Z");
        let last = texts(dictionary.lookup(&key("ununix32535215999")).unwrap());
        assert_eq!(last[1], "3000-12-31T23:59:59Z");
        for reading in [
            "ununix32535216000",
            "ununix99999999999999999",
            "ununix99999999999999999999",
        ] {
            assert!(dictionary.lookup(&key(reading)).unwrap().is_empty(), "{reading}");
        }
        let uuid = texts(dictionary.lookup(&key("uuid")).unwrap()).remove(0);
        let shape: String = uuid
            .chars()
            .map(|c| if c.is_ascii_hexdigit() { 'x' } else { c })
            .collect();
        assert_eq!(shape, "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx");
        assert!(
            uuid.as_bytes()[14] == b'4' && b"89ab".contains(&uuid.as_bytes()[19]),
            "{uuid}"
        );
    }

    #[test]
    fn a_registered_word_that_reads_as_a_call_is_learned_as_text() {
        let personal = Arc::new(PersonalDictionary::default());
        let dictionary = Numeric(Arc::clone(&personal));
        let word = Candidate {
            source: Some("(lua one)".to_owned()),
            ..Candidate::new("(lua one)")
        };
        dictionary.learn(&key("x"), &word).unwrap();
        assert_eq!(texts(personal.lookup(&key("x")).unwrap()), ["(lua one)"]);
    }
}
