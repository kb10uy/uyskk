// Runs Fcitx in the process of a test, with the addon and a text field that records what it gets.

#include <exception>
#include <iostream>
#include <memory>
#include <sstream>
#include <string>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/eventdispatcher.h>
#include <fcitx-utils/key.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputmethodgroup.h>
#include <fcitx/inputmethodmanager.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>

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

// Each line of the answer is the key, whether it was accepted, everything committed so far, and the preedit.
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
        } else {
            fcitx::KeyEvent event(&field, fcitx::Key(token));
            accepted = field.keyEvent(event);
        }
        answer << token << '|' << accepted << '|' << field.committed << '|' << field.preedit << '\n';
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
        char enable[] = "--enable=keyboard,uyskk-test";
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
