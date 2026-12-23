#include <memory>
#include <string>
#include <utility>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/textformatflags.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputcontextproperty.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/text.h>
#include <fcitx/userinterface.h>

#include "uyskk.h"

namespace {

struct ShelfDeleter {
    void operator()(UyskkShelf *shelf) const { uyskk_shelf_free(shelf); }
};

struct SessionDeleter {
    void operator()(UyskkSession *session) const { uyskk_session_free(session); }
};

using ShelfPointer = std::unique_ptr<UyskkShelf, ShelfDeleter>;

class Session : public fcitx::InputContextProperty {
public:
    explicit Session(const UyskkShelf *shelf) : session_(uyskk_session_new(shelf)) {}

    UyskkSession *get() const { return session_.get(); }

private:
    std::unique_ptr<UyskkSession, SessionDeleter> session_;
};

class Engine : public fcitx::InputMethodEngineV2 {
public:
    Engine(fcitx::Instance *instance, ShelfPointer shelf)
        : shelf_(std::move(shelf)), sessions_([this](fcitx::InputContext &) { return new Session(shelf_.get()); }) {
        instance->inputContextManager().registerProperty("uyskkSession", &sessions_);
    }

    void keyEvent(const fcitx::InputMethodEntry &, fcitx::KeyEvent &event) override {
        if (event.isRelease()) {
            return;
        }
        auto *context = event.inputContext();
        auto *session = context->propertyFor(&sessions_)->get();
        // The normalized key would lose whether Shift was applied to a letter pressed with Ctrl.
        const auto key = event.rawKey();
        if (!uyskk_session_key(session, key.sym(), fcitx::Key::keySymToUnicode(key.sym()),
                               key.states().toInteger())) {
            return;
        }
        event.filterAndAccept();
        if (auto committed = uyskk_session_committed(session).string(); !committed.empty()) {
            context->commitString(committed);
        }
        draw(context, session);
    }

    void reset(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &event) override {
        auto *context = event.inputContext();
        auto *session = context->propertyFor(&sessions_)->get();
        uyskk_session_reset(session);
        draw(context, session);
    }

    void save() override { uyskk_shelf_save(shelf_.get()); }

private:
    static void draw(fcitx::InputContext *context, const UyskkSession *session) {
        auto &panel = context->inputPanel();
        panel.reset();
        if (auto text = uyskk_session_preedit(session).string(); !text.empty()) {
            const auto length = text.size();
            fcitx::Text preedit(std::move(text), fcitx::TextFormatFlag::Underline);
            preedit.setCursor(static_cast<int>(length));
            if (context->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) {
                panel.setClientPreedit(preedit);
            } else {
                panel.setPreedit(preedit);
            }
        }
        context->updatePreedit();
        context->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }

    ShelfPointer shelf_;
    fcitx::FactoryFor<Session> sessions_;
};

class Factory : public fcitx::AddonFactory {
public:
    // Fcitx goes on without the addon if this is null.
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        ShelfPointer shelf(uyskk_shelf_open());
        return shelf ? new Engine(manager->instance(), std::move(shelf)) : nullptr;
    }
};

} // namespace

// Rust exports the symbol that Fcitx looks up, because a cdylib hides those of the C++ objects.
extern "C" fcitx::AddonFactory *uyskk_addon_factory() {
    static Factory factory;
    return &factory;
}
