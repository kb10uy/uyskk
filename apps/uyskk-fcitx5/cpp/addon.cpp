#include <cstdint>
#include <ctime>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/event.h>
#include <fcitx-utils/eventloopinterface.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/textformatflags.h>
#include <fcitx/action.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/event.h>
#include <fcitx/globalconfig.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputcontextproperty.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/menu.h>
#include <fcitx/statusarea.h>
#include <fcitx/text.h>
#include <fcitx/userinterface.h>
#include <fcitx/userinterfacemanager.h>
#include <fcitx-module/clipboard/clipboard_public.h>

#include "uyskk.h"

namespace {

constexpr uint64_t NOTICE_MICROSECONDS = 5'000'000;

struct ShelfDeleter {
    void operator()(UyskkShelf *shelf) const { uyskk_shelf_free(shelf); }
};

struct SessionDeleter {
    void operator()(UyskkSession *session) const { uyskk_session_free(session); }
};

using ShelfPointer = std::unique_ptr<UyskkShelf, ShelfDeleter>;

// The engine of one input context, and what Fcitx shows of it.
class Session : public fcitx::InputContextProperty {
public:
    Session(fcitx::Instance *instance, fcitx::InputContext *context, const UyskkShelf *shelf)
        : instance_(instance), context_(context), session_(uyskk_session_new(shelf)),
          shownMode_(uyskk_session_mode(session_.get())) {}

    size_t mode() const { return uyskk_session_mode(session_.get()); }

    bool key(const fcitx::Key &key) {
        followCapabilities();
        const auto unicode = fcitx::Key::keySymToUnicode(key.sym());
        const auto states = key.states().toInteger();
        if (uyskk_session_pastes(session_.get(), key.sym(), unicode, states)) {
            const auto text = clipboard();
            return updateIf(uyskk_session_paste(session_.get(), text.data(), text.size()));
        }
        return updateIf(uyskk_session_key(session_.get(), key.sym(), unicode, states));
    }

    void select(size_t row) {
        followCapabilities();
        updateIf(uyskk_session_select(session_.get(), row));
    }

    void turnPage(bool forward) { updateIf(uyskk_session_turn_page(session_.get(), forward)); }

    void setMode(size_t mode) {
        uyskk_session_set_mode(session_.get(), mode);
        update();
    }

    void reload() {
        uyskk_session_reload(session_.get());
        update();
    }

    void fetch() {
        uyskk_session_update(session_.get());
        update();
    }

    void reset() {
        uyskk_session_reset(session_.get());
        update();
    }

private:
    void followCapabilities() {
        const auto secret = context_->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive);
        uyskk_session_set_learning(session_.get(), !secret);
    }

    // Empty as well if the clipboard addon of Fcitx is not there.
    std::string clipboard() const {
        auto *addon = instance_->addonManager().addon("clipboard", true);
        return addon ? addon->call<fcitx::IClipboard::clipboard>(context_) : "";
    }

    bool updateIf(bool consumed) {
        if (consumed) {
            update();
        } else if (noticeTimer_ && uyskk_session_notice(session_.get()).length == 0) {
            draw();
        }
        return consumed;
    }

    // Hand over what the engine committed and show its state.
    void update() {
        if (auto committed = uyskk_session_committed(session_.get()).string(); !committed.empty()) {
            context_->commitString(committed);
        }
        draw();
        if (mode() != shownMode_) {
            shownMode_ = mode();
            context_->updateUserInterface(fcitx::UserInterfaceComponent::StatusArea);
            if (instance_->globalConfig().showInputMethodInformation()) {
                instance_->showInputMethodInformation(context_);
            }
        }
    }

    void draw();

    fcitx::Instance *instance_;
    fcitx::InputContext *context_;
    std::unique_ptr<UyskkSession, SessionDeleter> session_;
    size_t shownMode_;
    std::unique_ptr<fcitx::EventSourceTime> noticeTimer_;
};

class Candidate : public fcitx::CandidateWord {
public:
    Candidate(Session *session, size_t index, const UyskkRow &row)
        : CandidateWord(fcitx::Text(row.text.string())), session_(session), index_(index) {
        setCustomLabel(fcitx::Text(row.label.string()));
        // A comment of an empty string would still be set apart from the text.
        if (row.annotation.length > 0) {
            setComment(fcitx::Text(row.annotation.string()));
        }
    }

    // This replaces the list that owns the candidate, so nothing here may be used after it.
    void select(fcitx::InputContext *) const override { session_->select(index_); }

private:
    Session *session_;
    size_t index_;
};

// One page as the engine divides it. The list belongs to the panel of the context that owns the session.
class Page : public fcitx::CandidateList, public fcitx::PageableCandidateList {
public:
    Page(Session *session, const UyskkSession *source, const UyskkPage &page)
        : session_(session), selected_(static_cast<int>(page.selected)), hasPrevious_(page.hasPrevious),
          hasNext_(page.hasNext) {
        for (size_t index = 0; index < page.count; ++index) {
            candidates_.push_back(std::make_unique<Candidate>(session, index, uyskk_session_row(source, index)));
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
    bool usedNextBefore() const override { return true; }

    // These replace the list, so nothing here may be used after them.
    void prev() override {
        if (hasPrevious_) {
            session_->turnPage(false);
        }
    }
    void next() override {
        if (hasNext_) {
            session_->turnPage(true);
        }
    }

private:
    Session *session_;
    std::vector<std::unique_ptr<Candidate>> candidates_;
    int selected_;
    bool hasPrevious_;
    bool hasNext_;
};

void Session::draw() {
    const auto *session = session_.get();
    auto &panel = context_->inputPanel();
    panel.reset();
    const auto page = uyskk_session_page(session);
    if (auto text = uyskk_session_preedit(session).string(); !text.empty()) {
        // The panel is placed at the cursor, and the list belongs below the start of the preedit.
        const auto cursor = page.count > 0 ? 0 : uyskk_session_cursor(session);
        fcitx::Text preedit(std::move(text), fcitx::TextFormatFlag::Underline);
        preedit.setCursor(static_cast<int>(cursor));
        if (context_->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) {
            panel.setClientPreedit(preedit);
        } else {
            panel.setPreedit(preedit);
        }
    }
    noticeTimer_.reset();
    if (auto notice = uyskk_session_notice(session).string(); !notice.empty()) {
        // The panel puts its own preedit right after this.
        panel.setAuxUp(fcitx::Text(panel.preedit().empty() ? notice : notice + " "));
        noticeTimer_ = instance_->eventLoop().addTimeEvent(
            CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + NOTICE_MICROSECONDS, 0,
            [this](fcitx::EventSourceTime *, uint64_t) {
                uyskk_session_dismiss_notice(session_.get());
                draw();
                return true;
            });
    }
    if (page.count > 0) {
        panel.setAuxDown(fcitx::Text(page.position.string()));
        panel.setCandidateList(std::make_unique<Page>(this, session, page));
    }
    context_->updatePreedit();
    context_->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
}

using Sessions = fcitx::FactoryFor<Session>;

std::string describe(size_t mode) {
    return uyskk_mode_glyph(mode).string() + " " + uyskk_mode_name(mode).string();
}

class ModeItem : public fcitx::Action {
public:
    ModeItem(const Sessions &sessions, size_t mode) : sessions_(sessions), mode_(mode) { setCheckable(true); }

    std::string shortText(fcitx::InputContext *) const override { return describe(mode_); }
    std::string icon(fcitx::InputContext *) const override { return ""; }
    bool isChecked(fcitx::InputContext *context) const override {
        return context->propertyFor(&sessions_)->mode() == mode_;
    }
    void activate(fcitx::InputContext *context) override { context->propertyFor(&sessions_)->setMode(mode_); }

private:
    const Sessions &sessions_;
    size_t mode_;
};

class ReloadItem : public fcitx::Action {
public:
    explicit ReloadItem(const Sessions &sessions) : sessions_(sessions) {}

    std::string shortText(fcitx::InputContext *) const override { return "設定を再読み込み"; }
    std::string icon(fcitx::InputContext *) const override { return "view-refresh"; }
    void activate(fcitx::InputContext *context) override { context->propertyFor(&sessions_)->reload(); }

private:
    const Sessions &sessions_;
};

class UpdateItem : public fcitx::Action {
public:
    explicit UpdateItem(const Sessions &sessions) : sessions_(sessions) {}

    std::string shortText(fcitx::InputContext *) const override { return "辞書を更新"; }
    std::string icon(fcitx::InputContext *) const override { return "system-software-update"; }
    void activate(fcitx::InputContext *context) override { context->propertyFor(&sessions_)->fetch(); }

private:
    const Sessions &sessions_;
};

// Shows the mode of an input context and opens the menu of all modes, the reload, and the update.
class ModeStatus : public fcitx::Action {
public:
    ModeStatus(const Sessions &sessions, fcitx::UserInterfaceManager &manager)
        : sessions_(sessions), reload_(sessions), update_(sessions) {
        for (size_t mode = 0; mode < uyskk_mode_count(); ++mode) {
            auto &item = items_.emplace_back(std::make_unique<ModeItem>(sessions, mode));
            manager.registerAction(item.get());
            menu_.addAction(item.get());
        }
        separator_.setSeparator(true);
        manager.registerAction(&separator_);
        menu_.addAction(&separator_);
        manager.registerAction(&reload_);
        menu_.addAction(&reload_);
        manager.registerAction(&update_);
        menu_.addAction(&update_);
        setMenu(&menu_);
        manager.registerAction(UYSKK_NAME "-mode", this);
    }

    std::string shortText(fcitx::InputContext *context) const override {
        return describe(context->propertyFor(&sessions_)->mode());
    }
    std::string longText(fcitx::InputContext *) const override { return "入力モード"; }
    std::string icon(fcitx::InputContext *) const override { return ""; }

private:
    const Sessions &sessions_;
    std::vector<std::unique_ptr<ModeItem>> items_;
    fcitx::SimpleAction separator_;
    ReloadItem reload_;
    UpdateItem update_;
    fcitx::Menu menu_;
};

class Engine : public fcitx::InputMethodEngineV2 {
public:
    Engine(fcitx::Instance *instance, ShelfPointer shelf)
        : shelf_(std::move(shelf)), sessions_([this, instance](fcitx::InputContext &context) {
              return new Session(instance, &context, shelf_.get());
          }),
          status_(sessions_, instance->userInterfaceManager()) {
        instance->inputContextManager().registerProperty(UYSKK_NAME "-session", &sessions_);
    }

    void activate(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &event) override {
        event.inputContext()->statusArea().addAction(fcitx::StatusGroup::InputMethod, &status_);
    }

    void keyEvent(const fcitx::InputMethodEntry &, fcitx::KeyEvent &event) override {
        // The normalized key would lose whether Shift was applied to a letter pressed with Ctrl.
        if (!event.isRelease() && session(*event.inputContext()).key(event.rawKey())) {
            event.filterAndAccept();
        }
    }

    void reset(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &event) override {
        session(*event.inputContext()).reset();
    }

    std::string subMode(const fcitx::InputMethodEntry &, fcitx::InputContext &context) override {
        return uyskk_mode_name(session(context).mode()).string();
    }

    std::string subModeLabelImpl(const fcitx::InputMethodEntry &, fcitx::InputContext &context) override {
        return uyskk_mode_glyph(session(context).mode()).string();
    }

    void save() override { uyskk_shelf_save(shelf_.get()); }

private:
    Session &session(fcitx::InputContext &context) { return *context.propertyFor(&sessions_); }

    ShelfPointer shelf_;
    Sessions sessions_;
    ModeStatus status_;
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
