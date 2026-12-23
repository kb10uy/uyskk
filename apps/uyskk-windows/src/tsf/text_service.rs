use std::{
    cell::{Cell, OnceCell, RefCell},
    mem::ManuallyDrop,
    ptr,
    rc::Rc,
    slice,
    sync::Arc,
};

use uyskk_core::{Choice, Config, DictionaryError, Engine, InputMode, ProcessResult};
use uyskk_protocol::FrontendSettings;
use windows::{
    Win32::{
        Foundation::{E_UNEXPECTED, LPARAM, RECT, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Variant::VARIANT,
        },
        UI::{
            Input::KeyboardAndMouse::GetFocus,
            TextServices::{
                CLSID_TF_CategoryMgr, GUID_COMPARTMENT_EMPTYCONTEXT, GUID_COMPARTMENT_KEYBOARD_DISABLED,
                GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
                GUID_PROP_ATTRIBUTE, IEnumTfDisplayAttributeInfo, ITfCandidateListUIElementBehavior, ITfCategoryMgr,
                ITfCompartmentEventSink, ITfCompartmentEventSink_Impl, ITfCompartmentMgr, ITfComposition,
                ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextComposition, ITfContextView,
                ITfDisplayAttributeInfo, ITfDisplayAttributeProvider, ITfDisplayAttributeProvider_Impl, ITfDocumentMgr,
                ITfEditSession, ITfEditSession_Impl, ITfInsertAtSelection, ITfKeyEventSink, ITfKeyEventSink_Impl,
                ITfKeystrokeMgr, ITfLangBarItemButton, ITfLangBarItemMgr, ITfRange, ITfSource,
                ITfTextInputProcessor_Impl, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfTextLayoutSink,
                ITfTextLayoutSink_Impl, ITfThreadFocusSink, ITfThreadFocusSink_Impl, ITfThreadMgr,
                ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl, ITfUIElementMgr, TF_AE_NONE, TF_ANCHOR_END,
                TF_ANCHOR_START, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_DEFAULT_SELECTION, TF_ES_ASYNCDONTCARE, TF_ES_READ,
                TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE, TfLayoutCode,
            },
        },
    },
    core::{BOOL, ComObject, Error, GUID, IUnknown, IUnknownImpl, Interface, Ref, Result, implement},
};

use super::{
    compartment::{self, Compartment, Subscription},
    display_attribute,
    indicator::Indicator,
    scope,
    ui_element::CandidateListElement,
};
use crate::ui::{
    candidate_window::CandidateWindow,
    candidates::{Page, Style},
    chip::ModeChip,
    drawing::Factories,
    notice::{self, Notice},
    placement,
};
use crate::{
    dictionary::{ServerDictionary, ensure_server_running},
    guard,
    input::{clipboard, key, mode},
    log,
    thread_bound::ThreadBound,
};

mod activation;
mod candidate_ui;
mod composition;
mod edit_session;

use activation::Activation;
use candidate_ui::{LayoutWatch, Listing};
use composition::Input;
use edit_session::Edit;
#[cfg(test)]
use edit_session::Session;

struct View {
    chip_on_focus: bool,
    chip_on_mode_change: bool,
    chip_duration: u32,
    initial_mode: Option<InputMode>,
    annotations: bool,
    style: Style,
}

impl View {
    fn new(settings: &FrontendSettings) -> Self {
        Self {
            chip_on_focus: settings.chip_on_focus,
            chip_on_mode_change: settings.chip_on_mode_change,
            chip_duration: settings.chip_duration,
            initial_mode: settings.initial_mode,
            annotations: settings.candidate_annotations,
            style: Style::new(
                &settings.candidate_font,
                settings.candidate_font_size,
                settings.candidate_max_width,
            ),
        }
    }
}

struct State {
    activation: RefCell<Option<Activation>>,
    engine: RefCell<Engine>,
    dictionary: Arc<ServerDictionary>,
    view: RefCell<View>,
    allowed_context: RefCell<Option<ITfContext>>,
    learning: Cell<bool>,
    input: RefCell<Rc<Input>>,
    candidates: RefCell<Option<CandidateWindow>>,
    listing: RefCell<Option<Listing>>,
    layout_watch: RefCell<Option<LayoutWatch>>,
    publishing: Cell<bool>,
    factories: OnceCell<Rc<Factories>>,
    chip: RefCell<Option<ModeChip>>,
    notice: RefCell<Option<Notice>>,
}

#[implement(
    ITfTextInputProcessorEx,
    ITfKeyEventSink,
    ITfCompositionSink,
    ITfDisplayAttributeProvider,
    ITfTextLayoutSink,
    ITfThreadFocusSink,
    ITfThreadMgrEventSink,
    ITfCompartmentEventSink,
    Agile = false
)]
pub struct TextService {
    state: ThreadBound<State>,
}

impl TextService {
    pub fn new() -> Self {
        let dictionary = Arc::new(ServerDictionary::new());
        let mut engine = Engine::new(Arc::new(Config::default()), dictionary.clone());
        engine.set_mode(InputMode::Direct);
        Self {
            state: ThreadBound::new(State {
                activation: RefCell::new(None),
                engine: RefCell::new(engine),
                dictionary,
                view: RefCell::new(View::new(&FrontendSettings::default())),
                allowed_context: RefCell::new(None),
                learning: Cell::new(true),
                input: RefCell::default(),
                candidates: RefCell::new(None),
                listing: RefCell::new(None),
                layout_watch: RefCell::new(None),
                publishing: Cell::new(false),
                factories: OnceCell::new(),
                chip: RefCell::new(None),
                notice: RefCell::new(None),
            }),
        }
    }
}

impl TextService_Impl {
    fn adopt_settings(&self, engine: &mut Engine) {
        let state = self.state.get();
        if let Some(settings) = state.dictionary.take_settings() {
            state.view.replace(View::new(&settings));
            match settings.config() {
                Ok(config) => engine.set_config(Arc::new(config)),
                Err(error) => log(&format!("applying the settings failed: {error}")),
            }
        }
    }

    fn shows_chip_on_focus(&self) -> bool {
        let state = self.state.get();
        state.dictionary.refresh_on_focus();
        if let Ok(mut engine) = state.engine.try_borrow_mut() {
            self.adopt_settings(&mut engine);
        }
        state.view.borrow().chip_on_focus
    }

    pub fn reload(&self) {
        let state = self.state.get();
        let reloaded = state.dictionary.reload();
        if let Ok(mut engine) = state.engine.try_borrow_mut() {
            self.adopt_settings(&mut engine);
        }
        self.notify(reloaded, notice::RELOADED);
    }

    pub fn update_dictionaries(&self) {
        self.notify(self.state.get().dictionary.update(), notice::UPDATING);
    }

    fn notify(&self, outcome: std::result::Result<(), DictionaryError>, done: &str) {
        let text = match outcome {
            Ok(()) => done.to_owned(),
            Err(error) => {
                log(&format!("a request to the server failed: {error}"));
                ensure_server_running();
                notice::text(&error.to_string())
            }
        };
        if let Some(context) = self.focused_context()
            && let Err(error) = self.request(&context, Edit::Notify(text), TF_ES_READ)
        {
            log(&format!("showing a notice failed: {error}"));
        }
    }

    fn activation<T>(&self, read: impl FnOnce(&Activation) -> T) -> Result<T> {
        let activation = self.state.get().activation.borrow();
        activation.as_ref().map(read).ok_or(Error::from(E_UNEXPECTED))
    }

    fn factories(&self) -> Result<Rc<Factories>> {
        let cell = &self.state.get().factories;
        if let Some(factories) = cell.get() {
            return Ok(factories.clone());
        }
        let factories = Rc::new(Factories::new()?);
        Ok(cell.get_or_init(|| factories).clone())
    }

    pub fn mode(&self) -> InputMode {
        self.state.get().engine.borrow().mode()
    }

    fn focused_context(&self) -> Option<ITfContext> {
        let thread_manager = self.activation(|activation| activation.thread_manager.clone()).ok()?;
        unsafe { thread_manager.GetFocus().ok()?.GetTop().ok() }
    }

    pub fn switch_mode(&self, mode: InputMode, context: Option<&ITfContext>) {
        let state = self.state.get();
        if self.mode() == mode {
            return;
        }
        state.engine.borrow_mut().set_mode(mode);
        let context = context.cloned().or_else(|| self.focused_context());
        let input = state.input.borrow().clone();
        if let Some(owner) = &input.context
            && input.composition.borrow().is_some()
            && let Err(error) = self.request(owner, Edit::Clear, TF_ES_READWRITE)
        {
            log(&format!("clearing the preedit failed: {error}"));
        }
        self.mode_changed(context.as_ref());
    }

    fn mode_changed(&self, context: Option<&ITfContext>) {
        if let Err(error) = self.publish_mode() {
            log(&format!("publishing the mode failed: {error}"));
        }
        if let Ok(Some(indicator)) = self.activation(|activation| activation.indicator.clone()) {
            indicator.refresh();
        }
        let chip = self.state.get().view.borrow().chip_on_mode_change;
        self.request_inspection(context, chip);
    }

    fn accepts_keys(&self, context: Option<&ITfContext>) -> bool {
        let Some(context) = context else {
            return false;
        };
        let disabled = context.cast::<ITfCompartmentMgr>().is_ok_and(|compartments| {
            compartment::is_set(&compartments, &GUID_COMPARTMENT_KEYBOARD_DISABLED)
                || compartment::is_set(&compartments, &GUID_COMPARTMENT_EMPTYCONTEXT)
        });
        let allowed_context = self.state.get().allowed_context.borrow();
        !disabled
            && allowed_context
                .as_ref()
                .is_some_and(|allowed_context| same(allowed_context, context))
    }

    fn wants(&self, wparam: WPARAM, lparam: LPARAM) -> bool {
        let engine = self.state.get().engine.borrow();
        key::mode_switch(wparam, engine.mode()).is_some()
            || key::from_message(wparam, lparam).is_some_and(|key| engine.would_consume(&key))
    }

    fn takes_keys(&self, context: Option<&ITfContext>) -> bool {
        if let Some(context) = context
            && self.state.get().input.borrow().composition.borrow().is_none()
        {
            let _ = self.request_as(context, Edit::Inspect { chip: false }, TF_ES_SYNC | TF_ES_READ);
        }
        self.accepts_keys(context)
    }

    fn drive(&self, context: &ITfContext, operate: impl FnOnce(&mut Engine) -> ProcessResult) -> bool {
        let mut engine = self.state.get().engine.borrow_mut();
        let previous = engine.mode();
        engine.set_learning(self.state.get().learning.get());
        let result = operate(&mut engine);
        self.adopt_settings(&mut engine);
        let annotations = self.state.get().view.borrow().annotations;
        let snapshot = engine.snapshot();
        let mode = snapshot.mode;
        let preedit = snapshot.preedit.to_string();
        let edit = Edit::Update {
            committed: result.committed.encode_utf16().collect(),
            caret: preedit[..snapshot.preedit.cursor()].encode_utf16().count(),
            preedit: preedit.encode_utf16().collect(),
            page: snapshot
                .candidates
                .as_ref()
                .and_then(|candidates| Page::new(candidates, annotations)),
            notice: result.error.as_ref().map(|error| notice::text(&error.to_string())),
        };
        drop(engine);
        if !result.consumed {
            return false;
        }
        if let Some(error) = &result.error {
            log(&format!("dictionary request failed: {error}"));
            ensure_server_running();
        }
        if let Err(error) = self.request(context, edit, TF_ES_READWRITE) {
            log(&format!("update failed: {error}"));
        }
        if mode != previous {
            self.mode_changed(Some(context));
        }
        true
    }

    fn request_inspection(&self, context: Option<&ITfContext>, chip: bool) {
        let Some(context) = context.cloned().or_else(|| self.focused_context()) else {
            return;
        };
        self.follow_context(Some(&context));
        if let Err(error) = self.request(&context, Edit::Inspect { chip }, TF_ES_READ) {
            log(&format!("inspecting the context failed: {error}"));
        }
    }

    fn inspect(&self, cookie: u32, context: &ITfContext, chip: bool) -> Result<()> {
        let state = self.state.get();
        let scopes = selection(cookie, context).map(|range| scope::scopes(cookie, context, &range).unwrap_or_default());
        let allowed = scopes.as_ref().is_some_and(|scopes| !scope::is_secret(scopes));
        state
            .learning
            .set(!scopes.is_some_and(|scopes| scope::is_private(&scopes)));
        *state.allowed_context.borrow_mut() = allowed.then(|| context.clone());
        if chip && self.accepts_keys(Some(context)) {
            self.show_chip(cookie, context)
        } else {
            self.hide_chip();
            Ok(())
        }
    }

    fn show_chip(&self, cookie: u32, context: &ITfContext) -> Result<()> {
        let state = self.state.get();
        let Some(caret) = caret_anchor(cookie, context) else {
            self.hide_chip();
            return Ok(());
        };
        if state.chip.borrow().is_none() {
            let chip = ModeChip::new(self.factories()?)?;
            *state.chip.borrow_mut() = Some(chip);
        }
        match state.chip.borrow().as_ref() {
            Some(chip) => chip.show(self.mode(), caret, state.view.borrow().chip_duration),
            None => Ok(()),
        }
    }

    fn hide_chip(&self) {
        if let Some(chip) = self.state.get().chip.borrow().as_ref() {
            chip.hide();
        }
    }

    fn show_notice(&self, cookie: u32, context: &ITfContext, text: &str) -> Result<()> {
        let state = self.state.get();
        let Some(caret) = caret_anchor(cookie, context) else {
            return Ok(());
        };
        self.hide_chip();
        if state.notice.borrow().is_none() {
            let notice = Notice::new(self.factories()?)?;
            *state.notice.borrow_mut() = Some(notice);
        }
        match state.notice.borrow().as_ref() {
            Some(notice) => notice.show(text, caret),
            None => Ok(()),
        }
    }

    fn hide_notice(&self) {
        if let Some(notice) = self.state.get().notice.borrow().as_ref() {
            notice.hide();
        }
    }

    fn publish_mode(&self) -> Result<()> {
        let state = self.state.get();
        let (client_id, open, conversion) = self.activation(|activation| {
            (
                activation.client_id,
                activation.open.clone(),
                activation.conversion.clone(),
            )
        })?;
        let (opened, flags) = mode::to_compartments(self.mode(), conversion.read());
        state.publishing.set(true);
        let result = conversion
            .write(client_id, flags)
            .and_then(|()| open.write(client_id, opened.into()));
        state.publishing.set(false);
        result
    }

    fn adopt_compartments(&self) -> Result<()> {
        let (open, conversion) =
            self.activation(|activation| (activation.open.clone(), activation.conversion.clone()))?;
        self.switch_mode(mode::from_compartments(open.read() != 0, conversion.read()), None);
        Ok(())
    }
}

fn same<T: Interface>(left: &T, right: &T) -> bool {
    matches!((left.cast::<IUnknown>(), right.cast::<IUnknown>()), (Ok(a), Ok(b)) if a == b)
}

fn selection(cookie: u32, context: &ITfContext) -> Option<ITfRange> {
    let mut selection = [TF_SELECTION::default()];
    let mut fetched = 0;
    unsafe {
        context
            .GetSelection(cookie, TF_DEFAULT_SELECTION, &mut selection, &mut fetched)
            .ok()?;
        ManuallyDrop::take(&mut selection[0].range)
    }
}

fn anchor(cookie: u32, context: &ITfContext, range: Option<ITfRange>) -> Option<RECT> {
    let mut extent = RECT::default();
    let mut clipped = BOOL::default();
    let read = range.ok_or(Error::from(E_UNEXPECTED)).and_then(|range| unsafe {
        context
            .GetActiveView()?
            .GetTextExt(cookie, &range, &mut extent, &mut clipped)
    });
    placement::anchor(read.map(|()| extent), || {
        let window = unsafe { context.GetActiveView().and_then(|view| view.GetWnd()) };
        let window = window.ok().filter(|window| !window.0.is_null());
        placement::window_corner(window.unwrap_or_else(|| unsafe { GetFocus() }))
    })
}

fn caret_anchor(cookie: u32, context: &ITfContext) -> Option<RECT> {
    anchor(cookie, context, selection(cookie, context))
}

impl ITfKeyEventSink_Impl for TextService_Impl {
    fn OnSetFocus(&self, _foreground: BOOL) -> Result<()> {
        Ok(())
    }

    fn OnTestKeyDown(&self, context: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard(|| {
            self.hide_chip();
            self.hide_notice();
            self.follow_context(context.as_ref());
            Ok((self.wants(wparam, lparam) && self.takes_keys(context.as_ref())).into())
        })
    }

    fn OnTestKeyUp(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnKeyDown(&self, context: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard(|| {
            self.hide_chip();
            self.hide_notice();
            self.follow_context(context.as_ref());
            if !self.wants(wparam, lparam) || !self.takes_keys(context.as_ref()) {
                return Ok(false.into());
            }
            if let Some(mode) = key::mode_switch(wparam, self.mode()) {
                self.switch_mode(mode, context.as_ref());
                return Ok(true.into());
            }
            let Some(key) = key::from_message(wparam, lparam) else {
                return Ok(false.into());
            };
            let consumed = self.drive(context.ok()?, |engine| {
                if engine.pastes(&key) {
                    engine.paste(&clipboard::text().unwrap_or_default())
                } else {
                    engine.process_key(&key)
                }
            });
            Ok(consumed.into())
        })
    }

    fn OnKeyUp(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnPreservedKey(&self, _context: Ref<ITfContext>, _id: *const GUID) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl ITfDisplayAttributeProvider_Impl for TextService_Impl {
    fn EnumDisplayAttributeInfo(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        Ok(display_attribute::enumerate())
    }

    fn GetDisplayAttributeInfo(&self, id: *const GUID) -> Result<ITfDisplayAttributeInfo> {
        display_attribute::find(id)
    }
}

impl ITfCompartmentEventSink_Impl for TextService_Impl {
    fn OnChange(&self, _id: *const GUID) -> Result<()> {
        guard(|| {
            if self.state.get().publishing.get() {
                return Ok(());
            }
            self.adopt_compartments()?;
            self.request_inspection(None, false);
            Ok(())
        })
    }
}

impl ITfThreadFocusSink_Impl for TextService_Impl {
    fn OnSetThreadFocus(&self) -> Result<()> {
        guard(|| {
            self.request_inspection(None, self.shows_chip_on_focus());
            Ok(())
        })
    }

    fn OnKillThreadFocus(&self) -> Result<()> {
        guard(|| {
            self.hide_candidates();
            self.hide_chip();
            self.hide_notice();
            Ok(())
        })
    }
}

impl ITfThreadMgrEventSink_Impl for TextService_Impl {
    fn OnInitDocumentMgr(&self, _document: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnUninitDocumentMgr(&self, _document: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnSetFocus(&self, focus: Ref<ITfDocumentMgr>, _previous: Ref<ITfDocumentMgr>) -> Result<()> {
        guard(|| {
            self.state.get().allowed_context.borrow_mut().take();
            let context = focus.as_ref().and_then(|document| unsafe { document.GetTop() }.ok());
            self.follow_context(context.as_ref());
            match context {
                Some(context) => self.request_inspection(Some(&context), self.shows_chip_on_focus()),
                None => self.hide_chip(),
            }
            Ok(())
        })
    }

    fn OnPushContext(&self, _context: Ref<ITfContext>) -> Result<()> {
        Ok(())
    }

    fn OnPopContext(&self, _context: Ref<ITfContext>) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use uyskk_core::{MemoryDictionary, parse_key_sequence};
    use windows::Win32::{
        Foundation::E_INVALIDARG,
        UI::{
            Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_A, VK_KANJI},
            TextServices::{
                IS_DEFAULT, IS_NUMERIC_PIN, IS_PASSWORD, IS_PRIVATE, ITextStoreACP, InputScope, TF_CLUIE_SELECTION,
                TF_CLUIE_STRING, TF_POPF_ALL,
            },
        },
    };

    use super::*;
    use crate::tsf::{
        text_store::Store,
        ui_element::testing::{Event, page, seen, thread_manager, watch},
    };

    const EVERYTHING: u32 = 0x3f;

    struct Host {
        service: ComObject<TextService>,
        _document: ITfDocumentMgr,
        context: ITfContext,
    }

    impl Host {
        fn new(thread_manager: &ITfThreadMgr, client_id: u32) -> Self {
            let service = ComObject::new(TextService::new());
            let sink: IUnknown = service.to_interface();
            let source: ITfSource = thread_manager.cast().unwrap();
            let compartments: ITfCompartmentMgr = thread_manager.cast().unwrap();
            let watch = |id: &GUID| Compartment::watch(&compartments, id, &sink).unwrap();
            *service.state.get().activation.borrow_mut() = Some(Activation {
                thread_manager: thread_manager.clone(),
                client_id,
                input_attribute: 0,
                keystrokes: None,
                _focus: Subscription::new(&source, &ITfThreadFocusSink::IID, &sink).unwrap(),
                _thread: Subscription::new(&source, &ITfThreadMgrEventSink::IID, &sink).unwrap(),
                open: watch(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE),
                conversion: watch(&GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION),
                indicator: None,
            });
            let document = unsafe { thread_manager.CreateDocumentMgr() }.unwrap();
            let mut context = None;
            let mut cookie = 0;
            unsafe { document.CreateContext(client_id, 0, None, &mut context, &mut cookie) }.unwrap();
            Self {
                service,
                _document: document,
                context: context.unwrap(),
            }
        }

        fn announce(&self, texts: &[&str], selected: usize) -> bool {
            self.service.announce(&self.context, &page(texts, selected))
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            let _ = ITfTextInputProcessor_Impl::Deactivate(&*self.service);
        }
    }

    #[test]
    fn an_application_that_lists_candidates_itself_is_told_about_every_page() {
        let (thread_manager, client_id) = thread_manager();
        let sink = watch(&thread_manager, false);
        let host = Host::new(&thread_manager, client_id);
        assert!(!host.announce(&["漢字", "感じ"], 0));
        assert!(!host.announce(&["漢字", "感じ"], 1));
        assert!(!host.announce(&["幹事"], 0));
        host.service.hide_candidates();
        host.service.hide_candidates();
        assert!(!host.announce(&["漢字", "感じ"], 0));
        drop(host);

        let expected: [Event; 6] = [
            ("begin", seen(EVERYTHING, &["漢字", "感じ"], 0)),
            ("update", seen(TF_CLUIE_SELECTION, &["漢字", "感じ"], 1)),
            ("update", seen(0x2 | TF_CLUIE_STRING | TF_CLUIE_SELECTION, &["幹事"], 0)),
            ("end", None),
            ("begin", seen(EVERYTHING, &["漢字", "感じ"], 0)),
            ("end", None),
        ];
        assert_eq!(*sink.0.get().events.borrow(), expected);
    }

    #[test]
    fn the_window_is_drawn_where_the_application_leaves_it_to_the_service() {
        let (thread_manager, client_id) = thread_manager();
        let host = Host::new(&thread_manager, client_id);
        assert!(host.announce(&["漢字"], 0));
        host.service.hide_candidates();

        let sink = watch(&thread_manager, true);
        assert!(host.announce(&["漢字"], 0));
        assert!(host.announce(&["感じ"], 0));
        assert_eq!(sink.0.get().events.borrow().len(), 2);
    }

    #[test]
    fn an_application_can_hide_the_list_later_and_the_ended_one_is_cut_off() {
        let (thread_manager, client_id) = thread_manager();
        let _sink = watch(&thread_manager, true);
        let host = Host::new(&thread_manager, client_id);
        assert!(host.announce(&["漢字"], 0));
        let mut elements = [None];
        let mut fetched = 0;
        unsafe {
            let manager: ITfUIElementMgr = thread_manager.cast().unwrap();
            manager
                .EnumUIElements()
                .unwrap()
                .Next(&mut elements, &mut fetched)
                .unwrap();
        }
        let list = elements[0].take().unwrap();
        unsafe { list.Show(false) }.unwrap();
        assert!(!host.announce(&["漢字"], 0));
        host.service.hide_candidates();
        unsafe { list.Show(true) }.unwrap();
        assert!(unsafe { list.IsShown() }.unwrap().as_bool());
        assert!(host.service.state.get().listing.borrow().is_none());
    }

    struct Field {
        host: Host,
        store: ComObject<Store>,
        document: ITfDocumentMgr,
        context: ITfContext,
    }

    impl Field {
        fn new(scopes: &[InputScope]) -> Self {
            let (thread_manager, client_id) = thread_manager();
            let host = Host::new(&thread_manager, client_id);
            let store = ComObject::new(Store::new(scopes));
            let owner: IUnknown = store.to_interface::<ITextStoreACP>().cast().unwrap();
            let document = unsafe { thread_manager.CreateDocumentMgr() }.unwrap();
            let mut context = None;
            let mut cookie = 0;
            unsafe {
                document
                    .CreateContext(client_id, 0, &owner, &mut context, &mut cookie)
                    .unwrap();
                document.Push(context.as_ref()).unwrap();
            }
            Self {
                host,
                store,
                document,
                context: context.unwrap(),
            }
        }

        fn set_scopes(&self, scopes: &[InputScope]) {
            *self.store.0.get().scopes.borrow_mut() = scopes.to_vec();
        }

        fn locks(&self) -> u32 {
            self.store.0.get().locks.get()
        }

        fn would_take(&self, key: VIRTUAL_KEY) -> bool {
            let keys: ITfKeyEventSink = self.host.service.to_interface();
            let taken = unsafe { keys.OnTestKeyDown(&self.context, WPARAM(key.0.into()), LPARAM(0)) };
            taken.unwrap().as_bool()
        }

        fn takes(&self, key: VIRTUAL_KEY) -> bool {
            let keys: ITfKeyEventSink = self.host.service.to_interface();
            let taken = unsafe { keys.OnKeyDown(&self.context, WPARAM(key.0.into()), LPARAM(0)) };
            taken.unwrap().as_bool()
        }
    }

    impl Drop for Field {
        fn drop(&mut self) {
            let _ = unsafe { self.document.Pop(TF_POPF_ALL) };
        }
    }

    fn listed() -> (Field, ITfCandidateListUIElementBehavior) {
        let field = Field::new(&[IS_DEFAULT]);
        let service = &field.host.service;
        let _sink = watch(&service.activation(|a| a.thread_manager.clone()).unwrap(), false);
        service.follow_context(Some(&field.context));
        let mut dictionary = MemoryDictionary::new();
        dictionary.insert("こう", &["候1", "候2", "候3", "候4", "候5", "候6", "候7"]);
        let mut engine = Engine::new(Arc::new(Config::default()), Arc::new(dictionary));
        for key in parse_key_sequence("K o u SPC SPC SPC SPC SPC").unwrap() {
            engine.process_key(&key);
        }
        let page = Page::new(engine.snapshot().candidates.as_ref().unwrap(), true).unwrap();
        *service.state.get().engine.borrow_mut() = engine;
        assert!(!service.announce(&field.context, &page));
        let mut elements = [None];
        let mut fetched = 0;
        unsafe {
            let manager: ITfUIElementMgr = service.activation(|a| a.thread_manager.cast()).unwrap().unwrap();
            manager
                .EnumUIElements()
                .unwrap()
                .Next(&mut elements, &mut fetched)
                .unwrap();
        }
        let list = elements[0].take().unwrap().cast().unwrap();
        (field, list)
    }

    fn preedit(field: &Field) -> String {
        let engine = field.host.service.state.get().engine.borrow();
        engine.snapshot().preedit.to_string()
    }

    #[test]
    fn an_application_selects_and_commits_from_the_list_it_draws() {
        let (field, list) = listed();
        unsafe {
            assert_eq!(list.SetSelection(3).unwrap_err().code(), E_INVALIDARG);
            assert_eq!(preedit(&field), "▼候5");
            list.SetSelection(2).unwrap();
            assert_eq!(preedit(&field), "▼候7");
            list.Finalize().unwrap();
            assert_eq!(preedit(&field), "");
            assert_eq!(list.Abort().unwrap_err().code(), E_UNEXPECTED);
        }
    }

    #[test]
    fn an_application_closes_the_list_it_draws() {
        let (field, list) = listed();
        unsafe {
            list.Abort().unwrap();
            assert_eq!(preedit(&field), "▽こう");
            assert_eq!(list.Finalize().unwrap_err().code(), E_UNEXPECTED);
        }
    }

    #[test]
    fn a_delayed_inspection_cannot_authorize_a_previous_context() {
        let field = Field::new(&[IS_DEFAULT]);
        let service = &field.host.service;
        assert!(field.would_take(VK_KANJI));
        let old = service.state.get().input.borrow().clone();
        let session: ITfEditSession = Session {
            service: service.clone(),
            input: ThreadBound::new(old.clone()),
            context: ThreadBound::new(field.context.clone()),
            edit: Edit::Inspect { chip: false },
        }
        .into();
        service.follow_context(Some(&field.host.context));
        service.follow_context(Some(&field.context));
        assert!(!Rc::ptr_eq(&old, &service.state.get().input.borrow()));
        unsafe {
            field.context.RequestEditSession(
                service.activation(|a| a.client_id).unwrap(),
                &session,
                TF_ES_SYNC | TF_ES_READ,
            )
        }
        .unwrap()
        .ok()
        .unwrap();
        assert!(!service.accepts_keys(Some(&field.context)));
        assert!(field.would_take(VK_KANJI));
    }

    #[test]
    fn a_password_field_gets_no_key_though_nothing_looked_at_it_before() {
        let field = Field::new(&[IS_DEFAULT, IS_PASSWORD]);
        assert!(!field.would_take(VK_KANJI));
        assert!(!field.takes(VK_KANJI));
        assert_eq!(field.host.service.mode(), InputMode::Direct);

        let plain = Field::new(&[IS_DEFAULT]);
        assert!(plain.would_take(VK_KANJI));
        assert!(plain.takes(VK_KANJI));
        assert_eq!(plain.host.service.mode(), InputMode::Hiragana);
    }

    #[test]
    fn a_private_field_takes_keys_and_learns_nothing() {
        let field = Field::new(&[IS_DEFAULT, IS_PRIVATE]);
        let learning = || field.host.service.state.get().learning.get();
        assert!(field.would_take(VK_KANJI));
        assert!(!learning());
        field.set_scopes(&[IS_DEFAULT]);
        assert!(field.takes(VK_KANJI));
        assert!(learning());
    }

    #[test]
    fn a_scope_that_changes_under_the_focus_is_followed() {
        let field = Field::new(&[]);
        assert!(field.would_take(VK_KANJI));
        field.set_scopes(&[IS_NUMERIC_PIN]);
        assert!(!field.would_take(VK_KANJI));
        assert!(!field.takes(VK_KANJI));
        field.set_scopes(&[IS_DEFAULT]);
        assert!(field.would_take(VK_KANJI));
    }

    #[test]
    fn a_key_that_the_service_does_not_want_reads_nothing() {
        let field = Field::new(&[IS_DEFAULT]);
        assert!(!field.would_take(VK_A));
        assert!(!field.takes(VK_A));
        assert_eq!(field.locks(), 0);
        assert!(field.would_take(VK_KANJI));
        assert_eq!(field.locks(), 1);
    }

    #[test]
    fn an_application_that_grants_no_lock_at_once_is_judged_by_what_was_found_before() {
        let field = Field::new(&[IS_PASSWORD]);
        field.store.0.get().refuses_synchronous_locks.set(true);
        field
            .host
            .service
            .state
            .get()
            .engine
            .borrow_mut()
            .set_mode(InputMode::Hiragana);
        assert!(!field.would_take(VK_KANJI));
        assert!(!field.takes(VK_A));
        field.host.service.request_inspection(Some(&field.context), false);
        assert!(!field.would_take(VK_KANJI));
        field.set_scopes(&[IS_DEFAULT]);
        assert!(!field.would_take(VK_KANJI));
        assert_eq!(field.locks(), 1);
        field.host.service.request_inspection(Some(&field.context), false);
        assert!(field.would_take(VK_KANJI));
    }
}
