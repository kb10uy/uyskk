// Runs Fcitx in the process of a test, with the addon and a text field that records what it gets.

#include <cstdlib>
#include <exception>
#include <filesystem>
#include <iostream>
#include <memory>
#include <sstream>
#include <string>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/eventdispatcher.h>
#include <fcitx-utils/key.h>
#include <fcitx/action.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputmethodgroup.h>
#include <fcitx/inputmethodmanager.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/menu.h>
#include <fcitx/statusarea.h>
#include <fcitx-module/clipboard/clipboard_public.h>

extern "C" fcitx::AddonFactory *uyskk_addon_factory();

namespace {

class Field : public fcitx::InputContext {
public:
    explicit Field(fcitx::InputContextManager &manager) : InputContext(manager, "uyskk-test") { created(); }
    ~Field() override { destroy(); }

    const char *frontend() const override { return "uyskk-test"; }

    std::string committed;
    std::string preedit;

protected:
    void commitStringImpl(const std::string &text) override { committed += text; }
    void deleteSurroundingTextImpl(int, unsigned int) override {}
    void forwardKeyImpl(const fcitx::ForwardKeyEvent &) override {}
    void updatePreeditImpl() override { preedit = inputPanel().clientPreedit().toString(); }
};

// The rows with the selected one in brackets, and the position.
std::string page(const fcitx::InputPanel &panel) {
    const auto list = panel.candidateList();
    if (!list) {
        return "";
    }
    std::string text;
    for (int index = 0; index < list->size(); ++index) {
        const auto row = list->label(index).toString() + list->candidate(index).textWithComment(":").toString();
        text += (index == list->cursorIndex() ? "[" + row + "]" : row) + " ";
    }
    return text + "(" + panel.auxDown().toString() + ")";
}

std::string shown(const auto &panel) {
    if constexpr (requires { panel.overlayMessage(); }) {
        if (const auto message = panel.overlayMessage().toString(); !message.empty()) {
            return message;
        }
    }
    return panel.auxUp().toString();
}

// While Fcitx shows a message: the message, the label, the text of the status area, and the checked items of its menu.
std::string mode(fcitx::Instance &instance, Field &field) {
    const auto message = shown(field.inputPanel());
    if (message != instance.inputMethodLabel(&field)) {
        return message;
    }
    auto *status = field.statusArea().actions(fcitx::StatusGroup::InputMethod).at(0);
    auto text = message + "," + instance.inputMethodLabel(&field) + "," + status->shortText(&field) + ",";
    for (auto *item : status->menu()->actions()) {
        text += item->isChecked(&field) ? item->shortText(&field) : "";
    }
    return text;
}

// Each line of the answer is the key, whether it was accepted, everything committed so far, the preedit, the
// page, and the input mode when it is announced or the notice. Instead of a key, `reset`, `click:` with a
// row, `previous`, `next`, and `menu:` with an item of the menu are what the application and Fcitx itself do.
// `copy:` with a text puts it in the clipboard, and `config:` with a file puts that file in the place of config.toml.
std::string type(fcitx::Instance &instance, std::istream &keys) {
    std::ostringstream answer;
    Field field(instance.inputContextManager());
    field.setCapabilityFlags(fcitx::CapabilityFlag::Preedit);
    field.focusIn();
    instance.setCurrentInputMethod(&field, "uyskk-test", true);
    for (std::string token; keys >> token;) {
        bool accepted = true;
        if (token == "reset") {
            field.reset();
        } else if (token.starts_with("click:")) {
            const auto list = field.inputPanel().candidateList();
            list->candidate(std::stoi(token.substr(6))).select(&field);
        } else if (token.starts_with("config:")) {
            const auto directory = std::filesystem::path(std::getenv("XDG_CONFIG_HOME")) / "uySKK";
            std::filesystem::rename(directory / token.substr(7), directory / "config.toml");
        } else if (token.starts_with("copy:")) {
            auto *clipboard = instance.addonManager().addon("clipboard", true);
            clipboard->call<fcitx::IClipboard::setClipboard>("", token.substr(5));
        } else if (token.starts_with("menu:")) {
            auto *status = field.statusArea().actions(fcitx::StatusGroup::InputMethod).at(0);
            status->menu()->actions().at(std::stoi(token.substr(5)))->activate(&field);
        } else if (token == "previous" || token == "next") {
            const auto list = field.inputPanel().candidateList();
            token == "next" ? list->toPageable()->next() : list->toPageable()->prev();
        } else {
            fcitx::KeyEvent event(&field, fcitx::Key(token));
            accepted = field.keyEvent(event);
        }
        answer << token << '|' << accepted << '|' << field.committed << '|' << field.preedit << '|'
               << page(field.inputPanel()) << '|' << mode(instance, field) << '\n';
    }
    return answer.str();
}

} // namespace

// Returns the length of the answer, or -1 if Fcitx did not run.
extern "C" long uyskk_harness_run(const char *keys, char *buffer, size_t capacity) {
    try {
        std::string answer;
        char name[] = "uyskk-test";
        char disable[] = "--disable=all";
        char enable[] = "--enable=keyboard,clipboard,uyskk-test";
        char *arguments[] = {name, disable, enable};
        fcitx::Instance instance(3, arguments);
        fcitx::StaticAddonRegistry registry{{"uyskk-test", uyskk_addon_factory()}};
        instance.addonManager().registerDefaultLoader(&registry);
        instance.eventDispatcher().schedule([&]() {
            auto &methods = instance.inputMethodManager();
            auto group = methods.currentGroup();
            group.inputMethodList().clear();
            group.inputMethodList().emplace_back("keyboard-us");
            group.inputMethodList().emplace_back("uyskk-test");
            group.setDefaultInputMethod("uyskk-test");
            methods.setGroup(group);
            std::istringstream stream(keys);
            answer = type(instance, stream);
            instance.exit();
        });
        if (instance.exec() != 0) {
            return -1;
        }
        return static_cast<long>(answer.copy(buffer, capacity));
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return -1;
    }
}
