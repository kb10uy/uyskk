use std::{
    env,
    ffi::{CString, c_char, c_long},
    fs, process,
};

#[link(name = "uyskk_harness", kind = "static")]
unsafe extern "C" {
    fn uyskk_harness_run(keys: *const c_char, buffer: *mut u8, capacity: usize) -> c_long;
}

const PERSONAL: &str = if cfg!(debug_assertions) {
    "personal.dic.dev"
} else {
    "personal.dic"
};

// The only test that touches the environment. The others do not read it.
#[test]
fn types_through_fcitx_and_saves_at_exit() {
    let directory = env::temp_dir().join(format!("uyskk-fcitx5-test-{}", process::id()));
    let _ = fs::remove_dir_all(&directory);
    let write = |path: &str, text: &str| {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let fill = |template: &str| {
        template
            .replace("@NAME@", "uyskk-test")
            .replace("@LABEL@", "uySKK")
            .replace("@LIBRARY@", "uyskk-test")
            .replace("SharedLibrary", "StaticLibrary")
    };
    write(
        "data/fcitx5/addon/uyskk-test.conf",
        &fill(include_str!("../data/addon.conf")),
    );
    write(
        "data/fcitx5/inputmethod/uyskk-test.conf",
        &fill(include_str!("../data/inputmethod.conf")),
    );
    write(
        "config/uySKK/base.dic",
        "かんじ /漢字/感じ/\nかき /火気/花器/夏季;夏/牡蠣/下記/\n",
    );
    write(
        "config/uySKK/config.toml",
        "rule = \"abbrev\"\n[[dictionaries]]\npath = \"base.dic\"\n\
         [view]\ncandidate_inline = 2\ncandidate_page_size = 2\n",
    );
    write(
        "config/uySKK/rules/abbrev.toml",
        "include = [\"default\"]\n[keymap.functions]\nabbrev = [\"@\"]\n",
    );
    write(
        "config/uySKK/rules/kana.toml",
        "include = [\"default\"]\n[keymap.functions]\ntoggle_kana = [\"#\"]\n",
    );
    write("config/uySKK/broken.toml", "dictionaries = 1\n");
    write(
        "config/uySKK/fixed.toml",
        "rule = \"kana\"\n[[dictionaries]]\npath = \"base.dic\"\n[[dictionaries]]\npath = \"missing.dic\"\n",
    );
    // Fcitx would translate the messages of the system.
    unsafe { env::set_var("LC_ALL", "C") };
    for (name, path) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        unsafe { env::set_var(name, directory.join(path)) };
    }

    let keys = CString::new(
        "k a K a n j i space space Control+j F1 Control+a at a reset l a Control+j a K a n j i space Return \
         K a k i space space space next previous previous Down s \
         K a k i space space space space next next click:0 \
         K a k i space space space X click:0 n Control+g reset \
         q a l a Control+j K a menu:2 a menu:4 menu:0 \
         config:broken.toml menu:6 a config:fixed.toml menu:6 a \
         K a k i space space numbersign menu:6 F1 Control+a \
         K a Control+v copy:貼付 Control+v Control+g Control+v K a k i space Control+v \
         K a Kanji a Kanji a",
    )
    .unwrap();
    let mut buffer = vec![0; 1 << 16];
    let length = unsafe { uyskk_harness_run(keys.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
    buffer.truncate(usize::try_from(length).expect("Fcitx did not run"));
    let answer = String::from_utf8(buffer)
        .unwrap()
        .replace(directory.to_str().unwrap(), "DIR");
    assert_eq!(
        answer.lines().collect::<Vec<_>>(),
        [
            "k|1||k||",
            "a|1|か|||",
            "K|1|か|▽k||",
            "a|1|か|▽か||",
            "n|1|か|▽かn||",
            "j|1|か|▽かんj||",
            "i|1|か|▽かんじ||",
            "space|1|か|▼漢字||",
            "space|1|か|▼感じ||",
            "Control+j|1|か感じ|||",
            "F1|0|か感じ|||",
            "Control+a|0|か感じ|||",
            "at|1|か感じ|▽||",
            "a|1|か感じ|▽a||",
            "reset|1|か感じ|||",
            "l|1|か感じ|||A,A,A 直接入力,A 直接入力",
            "a|0|か感じ|||",
            "Control+j|1|か感じ|||あ,あ,あ ひらがな,あ ひらがな",
            "a|1|か感じあ|||",
            "K|1|か感じあ|▽k||",
            "a|1|か感じあ|▽か||",
            "n|1|か感じあ|▽かn||",
            "j|1|か感じあ|▽かんj||",
            "i|1|か感じあ|▽かんじ||",
            "space|1|か感じあ|▼感じ||",
            "Return|1|か感じあ感じ|||",
            "K|1|か感じあ感じ|▽k||",
            "a|1|か感じあ感じ|▽か||",
            "k|1|か感じあ感じ|▽かk||",
            "i|1|か感じあ感じ|▽かき||",
            "space|1|か感じあ感じ|▼火気||",
            "space|1|か感じあ感じ|▼花器||",
            "space|1|か感じあ感じ|▼夏季|[A. 夏季:夏] S. 牡蠣 (3 / 5)|",
            "next|1|か感じあ感じ|▼下記|[A. 下記] (5 / 5)|",
            "previous|1|か感じあ感じ|▼夏季|[A. 夏季:夏] S. 牡蠣 (3 / 5)|",
            "previous|1|か感じあ感じ|▼夏季|[A. 夏季:夏] S. 牡蠣 (3 / 5)|",
            "Down|1|か感じあ感じ|▼牡蠣|A. 夏季:夏 [S. 牡蠣] (4 / 5)|",
            "s|1|か感じあ感じ牡蠣|||",
            "K|1|か感じあ感じ牡蠣|▽k||",
            "a|1|か感じあ感じ牡蠣|▽か||",
            "k|1|か感じあ感じ牡蠣|▽かk||",
            "i|1|か感じあ感じ牡蠣|▽かき||",
            "space|1|か感じあ感じ牡蠣|▼牡蠣||",
            "space|1|か感じあ感じ牡蠣|▼火気||",
            "space|1|か感じあ感じ牡蠣|▼花器|[A. 花器] S. 夏季:夏 (3 / 5)|",
            "space|1|か感じあ感じ牡蠣|▼下記|[A. 下記] (5 / 5)|",
            "next|1|か感じあ感じ牡蠣|▼下記|[A. 下記] (5 / 5)|",
            "next|1|か感じあ感じ牡蠣|▼下記|[A. 下記] (5 / 5)|",
            "click:0|1|か感じあ感じ牡蠣下記|||",
            "K|1|か感じあ感じ牡蠣下記|▽k||",
            "a|1|か感じあ感じ牡蠣下記|▽か||",
            "k|1|か感じあ感じ牡蠣下記|▽かk||",
            "i|1|か感じあ感じ牡蠣下記|▽かき||",
            "space|1|か感じあ感じ牡蠣下記|▼下記||",
            "space|1|か感じあ感じ牡蠣下記|▼牡蠣||",
            "space|1|か感じあ感じ牡蠣下記|▼火気|[A. 火気] S. 花器 (3 / 5)|",
            "X|1|か感じあ感じ牡蠣下記|▼火気[削除?(Y/n)]|[A. 火気] S. 花器 (3 / 5)|",
            "click:0|1|か感じあ感じ牡蠣下記|▼火気[削除?(Y/n)]|[A. 火気] S. 花器 (3 / 5)|",
            "n|1|か感じあ感じ牡蠣下記|▼火気|[A. 火気] S. 花器 (3 / 5)|",
            "Control+g|1|か感じあ感じ牡蠣下記|▽かき||",
            "reset|1|か感じあ感じ牡蠣下記|||",
            "q|1|か感じあ感じ牡蠣下記|||ア,ア,ア カタカナ,ア カタカナ",
            "a|1|か感じあ感じ牡蠣下記ア|||",
            "l|1|か感じあ感じ牡蠣下記ア|||A,A,A 直接入力,A 直接入力",
            "a|0|か感じあ感じ牡蠣下記ア|||",
            "Control+j|1|か感じあ感じ牡蠣下記ア|||あ,あ,あ ひらがな,あ ひらがな",
            "K|1|か感じあ感じ牡蠣下記ア|▽k||",
            "a|1|か感じあ感じ牡蠣下記ア|▽か||",
            "menu:2|1|か感じあ感じ牡蠣下記ア|||ｱ,ｱ,ｱ 半角カタカナ,ｱ 半角カタカナ",
            "a|1|か感じあ感じ牡蠣下記アｱ|||",
            "menu:4|1|か感じあ感じ牡蠣下記アｱ|||A,A,A 直接入力,A 直接入力",
            "menu:0|1|か感じあ感じ牡蠣下記アｱ|||あ,あ,あ ひらがな,あ ひらがな",
            "config:broken.toml|1|か感じあ感じ牡蠣下記アｱ|||あ,あ,あ ひらがな,あ ひらがな",
            "menu:6|1|か感じあ感じ牡蠣下記アｱ|||uySKK: DIR/config/uySKK/config.toml: TOML parse error at line 1, column 16",
            "a|1|か感じあ感じ牡蠣下記アｱあ|||",
            "config:fixed.toml|1|か感じあ感じ牡蠣下記アｱあ|||",
            "menu:6|1|か感じあ感じ牡蠣下記アｱあ|||uySKK: 設定を再読み込みしました",
            "a|1|か感じあ感じ牡蠣下記アｱああ|||",
            "K|1|か感じあ感じ牡蠣下記アｱああ|▽k||",
            "a|1|か感じあ感じ牡蠣下記アｱああ|▽か||",
            "k|1|か感じあ感じ牡蠣下記アｱああ|▽かk||",
            "i|1|か感じあ感じ牡蠣下記アｱああ|▽かき||",
            "space|1|か感じあ感じ牡蠣下記アｱああ|▼下記||uySKK: DIR/config/uySKK/missing.dic: No such file or directory (os error 2)",
            "space|1|か感じあ感じ牡蠣下記アｱああ|▼牡蠣||",
            "numbersign|1|か感じあ感じ牡蠣下記アｱああ牡蠣|||ア,ア,ア カタカナ,ア カタカナ",
            "menu:6|1|か感じあ感じ牡蠣下記アｱああ牡蠣|||uySKK: 設定を再読み込みしました",
            "F1|0|か感じあ感じ牡蠣下記アｱああ牡蠣|||uySKK: 設定を再読み込みしました",
            "Control+a|0|か感じあ感じ牡蠣下記アｱああ牡蠣|||",
            "K|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽k||",
            "a|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カ||",
            "Control+v|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カ||",
            "copy:貼付|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カ||",
            "Control+v|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カ貼付||",
            "Control+g|1|か感じあ感じ牡蠣下記アｱああ牡蠣|||",
            "Control+v|0|か感じあ感じ牡蠣下記アｱああ牡蠣|||",
            "K|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽k||",
            "a|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カ||",
            "k|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カk||",
            "i|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▽カキ||",
            "space|1|か感じあ感じ牡蠣下記アｱああ牡蠣|▼牡蠣||uySKK: DIR/config/uySKK/missing.dic: No such file or directory (os error 2)",
            "Control+v|1|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付|||",
            "K|1|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付|▽k||",
            "a|1|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付|▽カ||",
            "Kanji|1|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付|||A,A,A 直接入力,A 直接入力",
            "a|0|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付|||",
            "Kanji|1|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付|||あ,あ,あ ひらがな,あ ひらがな",
            "a|1|か感じあ感じ牡蠣下記アｱああ牡蠣牡蠣貼付あ|||",
        ]
    );
    // Nothing waited for the delayed save, so this is the one at exit.
    let personal = fs::read_to_string(directory.join("data/uySKK").join(PERSONAL)).unwrap();
    assert!(personal.contains("かんじ /感じ/"), "{personal}");
    fs::remove_dir_all(directory).unwrap();
}
