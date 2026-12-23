#include <memory>
#include <string>
#include <utility>
#include <vector>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/textformatflags.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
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

void draw(fcitx::InputContext *context, UyskkSession *session);

// Hand over what the session committed and show its state.
void update(fcitx::InputContext *context, UyskkSession *session) {
    if (auto committed = uyskk_session_committed(session).string(); !committed.empty()) {
        context->commitString(committed);
    }
    draw(context, session);
}

class Candidate : public fcitx::CandidateWord {
public:
    Candidate(UyskkSession *session, size_t index, const UyskkRow &row)
        : CandidateWord(fcitx::Text(row.text.string())), session_(session), index_(index) {
        setCustomLabel(fcitx::Text(row.label.string()));
        // A comment of an empty string would still be set apart from the text.
        if (row.annotation.length > 0) {
            setComment(fcitx::Text(row.annotation.string()));
        }
    }

    // Drawing replaces the list that owns this candidate, so nothing here is used after it.
    void select(fcitx::InputContext *context) const override {
        auto *session = session_;
        if (uyskk_session_select(session, index_)) {
            update(context, session);
        }
    }

private:
    UyskkSession *session_;
    size_t index_;
};

// One page as the engine divides it. The list belongs to the panel of the context that owns the session.
class Page : public fcitx::CandidateList, public fcitx::PageableCandidateList {
public:
    Page(fcitx::InputContext *context, UyskkSession *session, const UyskkPage &page)
        : context_(context), session_(session), selected_(static_cast<int>(page.selected)),
          hasPrevious_(page.hasPrevious), hasNext_(page.hasNext) {
        for (size_t index = 0; index < page.count; ++index) {
            candidates_.push_back(std::make_unique<Candidate>(session, index, uyskk_session_row(session, index)));
        }
        setPageable(this);
    }

    const fcitx::Text &label(int index) const override { return candidate(index).customLabel(); }
    const fcitx::CandidateWord &candidate(int index) const override { return *candidates_.at(index); }
    int size() const override { return static_cast<int>(candidates_.size()); }
    int cursorIndex() const override { return selected_; }
    fcitx::CandidateLayoutHint layoutHint() const override { return fcitx::CandidateLayoutHint::Vertical; }

    bool hasPrev() const override { return hasPrevious_; }
    bool hasNext() const override { return hasNext_; }
    void prev() override { turn(false); }
    void next() override { turn(true); }
    bool usedNextBefore() const override { return true; }

private:
    // Drawing replaces this list, so nothing here is used after it.
    void turn(bool forward) {
        auto *context = context_;
        auto *session = session_;
        if ((forward ? hasNext_ : hasPrevious_) && uyskk_session_turn_page(session, forward)) {
            update(context, session);
        }
    }

    fcitx::InputContext *context_;
    UyskkSession *session_;
    std::vector<std::unique_ptr<Candidate>> candidates_;
    int selected_;
    bool hasPrevious_;
    bool hasNext_;
};

void draw(fcitx::InputContext *context, UyskkSession *session) {
    auto &panel = context->inputPanel();
    panel.reset();
    const auto page = uyskk_session_page(session);
    if (auto text = uyskk_session_preedit(session).string(); !text.empty()) {
        // The panel is placed at the cursor, and the list belongs below the start of the preedit.
        const auto cursor = page.count > 0 ? 0 : text.size();
        fcitx::Text preedit(std::move(text), fcitx::TextFormatFlag::Underline);
        preedit.setCursor(static_cast<int>(cursor));
        if (context->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) {
            panel.setClientPreedit(preedit);
        } else {
            panel.setPreedit(preedit);
        }
    }
    if (page.count > 0) {
        panel.setAuxDown(fcitx::Text(page.position.string()));
        panel.setCandidateList(std::make_unique<Page>(context, session, page));
    }
    context->updatePreedit();
    context->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
}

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
        update(context, session);
    }

    void reset(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &event) override {
        auto *context = event.inputContext();
        auto *session = context->propertyFor(&sessions_)->get();
        uyskk_session_reset(session);
        draw(context, session);
    }

    void save() override { uyskk_shelf_save(shelf_.get()); }

private:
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
