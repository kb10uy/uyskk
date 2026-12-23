use std::{
    cell::{Cell, OnceCell, RefCell},
    mem::ManuallyDrop,
    ptr,
    rc::Rc,
    slice,
    sync::Arc,
};

use uyskk_core::{Config, Engine, InputMode};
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
                GUID_PROP_ATTRIBUTE, IEnumTfDisplayAttributeInfo, ITfCandidateListUIElement, ITfCategoryMgr,
                ITfCompartmentEventSink, ITfCompartmentEventSink_Impl, ITfCompartmentMgr, ITfComposition,
                ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextComposition, ITfContextView,
                ITfDisplayAttributeInfo, ITfDisplayAttributeProvider, ITfDisplayAttributeProvider_Impl, ITfDocumentMgr,
                ITfEditSession, ITfEditSession_Impl, ITfInsertAtSelection, ITfKeyEventSink, ITfKeyEventSink_Impl,
                ITfKeystrokeMgr, ITfLangBarItemButton, ITfLangBarItemMgr, ITfRange, ITfSource,
                ITfTextInputProcessor_Impl, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfTextLayoutSink,
                ITfTextLayoutSink_Impl, ITfThreadFocusSink, ITfThreadFocusSink_Impl, ITfThreadMgr,
                ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl, ITfUIElementMgr, TF_AE_NONE, TF_ANCHOR_END,
                TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_DEFAULT_SELECTION, TF_ES_ASYNCDONTCARE, TF_ES_READ, TF_ES_READWRITE,
                TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TF_SELECTIONSTYLE, TfLayoutCode,
            },
        },
    },
    core::{BOOL, ComObject, Error, GUID, IUnknown, IUnknownImpl, Interface, Ref, Result, implement},
};

use crate::{
    candidate_window::CandidateWindow,
    candidates::Page,
    chip::ModeChip,
    clipboard,
    compartment::{self, Compartment},
    dictionary::ServerDictionary,
    display_attribute,
    drawing::Factories,
    guard,
    indicator::Indicator,
    key, log, mode,
    notice::{self, Notice},
    placement, scope, server,
    thread_bound::ThreadBound,
    ui_element::CandidateListElement,
};

struct Activation {
    thread_manager: ITfThreadMgr,
    client_id: u32,
    input_attribute: u32,
    focus_cookie: u32,
    thread_cookie: u32,
    open: Compartment,
    conversion: Compartment,
    indicator: Option<ComObject<Indicator>>,
}

struct LayoutWatch {
    context: ITfContext,
    cookie: u32,
}

struct Listing {
    element: ComObject<CandidateListElement>,
    manager: ITfUIElementMgr,
    id: u32,
}

#[derive(Default)]
struct Input {
    context: Option<ITfContext>,
    composition: RefCell<Option<ITfComposition>>,
}

struct State {
    activation: RefCell<Option<Activation>>,
    engine: RefCell<Engine>,
    dictionary: Arc<ServerDictionary>,
    chip_on_focus: Cell<bool>,
    allowed_context: RefCell<Option<ITfContext>>,
    input: RefCell<Rc<Input>>,
    candidates: RefCell<Option<CandidateWindow>>,
    listing: RefCell<Option<Listing>>,
    layout_watch: RefCell<Option<LayoutWatch>>,
    publishing: Cell<bool>,
    factories: OnceCell<Rc<Factories>>,
    chip: RefCell<Option<ModeChip>>,
    notice: RefCell<Option<Notice>>,
}

enum Edit {
    Update {
        committed: Vec<u16>,
        preedit: Vec<u16>,
        page: Option<Page>,
        notice: Option<String>,
    },
    Clear,
    Reposition,
    Present,
    Inspect {
        chip: bool,
    },
    Notify(String),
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
                chip_on_focus: Cell::new(true),
                allowed_context: RefCell::new(None),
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
            state.chip_on_focus.set(settings.chip_on_focus);
            match settings.config() {
                Ok(config) => engine.set_config(Arc::new(config)),
                Err(error) => log(&format!("applying the settings failed: {error}")),
            }
        }
    }

    fn shows_chip_on_focus(&self) -> bool {
        let state = self.state.get();
        state.dictionary.refresh();
        if let Ok(mut engine) = state.engine.try_borrow_mut() {
            self.adopt_settings(&mut engine);
        }
        state.chip_on_focus.get()
    }

    pub fn reload(&self) {
        let state = self.state.get();
        let reloaded = state.dictionary.reload();
        if let Ok(mut engine) = state.engine.try_borrow_mut() {
            self.adopt_settings(&mut engine);
        }
        let text = match reloaded {
            Ok(()) => notice::RELOADED.to_owned(),
            Err(error) => {
                log(&format!("reloading failed: {error}"));
                server::ensure_running();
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
        self.state.get().engine.borrow().snapshot().mode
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
        self.request_inspection(context, true);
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
        key::mode_switch(wparam, engine.snapshot().mode).is_some()
            || key::from_message(wparam, lparam).is_some_and(|key| engine.would_consume(&key))
    }

    fn follow_context(&self, context: Option<&ITfContext>) {
        let state = self.state.get();
        let old = state.input.borrow().clone();
        match (old.context.as_ref(), context) {
            (Some(left), Some(right)) if same(left, right) => return,
            (None, None) => return,
            _ => {}
        }
        state.allowed_context.borrow_mut().take();
        state.engine.borrow_mut().reset();
        self.hide_candidates();
        self.hide_notice();
        *state.input.borrow_mut() = Rc::new(Input {
            context: context.cloned(),
            ..Input::default()
        });
        if let Some(owner) = &old.context
            && old.composition.borrow().is_some()
            && let Err(error) = self.request_for(owner, Edit::Clear, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, old.clone())
        {
            log(&format!("ending the previous composition failed: {error}"));
        }
    }

    fn takes_keys(&self, context: Option<&ITfContext>) -> bool {
        if let Some(context) = context
            && self.state.get().input.borrow().composition.borrow().is_none()
        {
            let _ = self.request_as(context, Edit::Inspect { chip: false }, TF_ES_SYNC | TF_ES_READ);
        }
        self.accepts_keys(context)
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
        let allowed = selection(cookie, context).is_some_and(|range| !scope::conceals(cookie, context, &range));
        *self.state.get().allowed_context.borrow_mut() = allowed.then(|| context.clone());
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
            Some(chip) => chip.show(self.mode(), caret),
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

    fn add_indicator(&self, thread_manager: &ITfThreadMgr) -> Result<ComObject<Indicator>> {
        let indicator = ComObject::new(Indicator::new(self.to_object(), self.factories()?));
        let item: ITfLangBarItemButton = indicator.to_interface();
        unsafe { thread_manager.cast::<ITfLangBarItemMgr>()?.AddItem(&item) }?;
        Ok(indicator)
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

    fn request(&self, context: &ITfContext, edit: Edit, access: TF_CONTEXT_EDIT_CONTEXT_FLAGS) -> Result<()> {
        self.request_as(context, edit, TF_ES_ASYNCDONTCARE | access)
    }

    fn request_as(&self, context: &ITfContext, edit: Edit, flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS) -> Result<()> {
        let input = self.state.get().input.borrow().clone();
        self.request_for(context, edit, flags, input)
    }

    fn request_for(
        &self,
        context: &ITfContext,
        edit: Edit,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        input: Rc<Input>,
    ) -> Result<()> {
        let client_id = self.activation(|activation| activation.client_id)?;
        let session: ITfEditSession = Session {
            service: self.to_object(),
            input: ThreadBound::new(input),
            context: ThreadBound::new(context.clone()),
            edit,
        }
        .into();
        unsafe { context.RequestEditSession(client_id, &session, flags) }?.ok()
    }

    fn update(
        &self,
        cookie: u32,
        context: &ITfContext,
        input: &Rc<Input>,
        committed: &[u16],
        preedit: &[u16],
        page: Option<&Page>,
    ) -> Result<()> {
        let state = self.state.get();
        let input_attribute = self.activation(|activation| activation.input_attribute)?;
        let current = Rc::ptr_eq(input, &state.input.borrow());
        let preedit = if current { preedit } else { &[] };
        let existing = input.composition.borrow().clone();
        let composition = match existing {
            Some(composition) => composition,
            None if committed.is_empty() && preedit.is_empty() => return Ok(()),
            None => {
                let composition = self.start_composition(cookie, context)?;
                *input.composition.borrow_mut() = Some(composition.clone());
                composition
            }
        };
        unsafe {
            let range = composition.GetRange()?;
            range.SetText(cookie, 0, &[committed, preedit].concat())?;
            let attribute = context.GetProperty(&GUID_PROP_ATTRIBUTE)?;
            attribute.Clear(cookie, &range)?;
            if !committed.is_empty() {
                let start = range.Clone()?;
                let mut shifted = 0;
                start.ShiftStart(cookie, committed.len() as i32, &mut shifted, ptr::null())?;
                composition.ShiftStart(cookie, &start)?;
            }
            if !preedit.is_empty() {
                let value = VARIANT::from(input_attribute as i32);
                attribute.SetValue(cookie, &composition.GetRange()?, &value)?;
            }
            range.Collapse(cookie, TF_ANCHOR_END)?;
            select(context, cookie, range)?;
            if preedit.is_empty() {
                input.composition.borrow_mut().take();
                composition.EndComposition(cookie)?;
            }
        }
        if !current {
            return Ok(());
        }
        match page {
            Some(page) if !preedit.is_empty() => {
                if let Err(error) = self.show_candidates(cookie, context, &composition, page) {
                    log(&format!("showing candidates failed: {error}"));
                }
            }
            _ => self.hide_candidates(),
        }
        Ok(())
    }

    fn start_composition(&self, cookie: u32, context: &ITfContext) -> Result<ITfComposition> {
        let sink: ITfCompositionSink = self.to_interface();
        let composition = unsafe {
            let range = context
                .cast::<ITfInsertAtSelection>()?
                .InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, &[])?;
            context
                .cast::<ITfContextComposition>()?
                .StartComposition(cookie, &range, &sink)?
        };
        Ok(composition)
    }

    fn show_candidates(
        &self,
        cookie: u32,
        context: &ITfContext,
        composition: &ITfComposition,
        page: &Page,
    ) -> Result<()> {
        if self.announce(context, page) {
            self.draw_candidates(cookie, context, composition, page)
        } else {
            self.conceal_candidates();
            Ok(())
        }
    }

    fn announce(&self, context: &ITfContext, page: &Page) -> bool {
        let state = self.state.get();
        let current = state
            .listing
            .borrow()
            .as_ref()
            .map(|listing| (listing.element.clone(), listing.manager.clone(), listing.id));
        if let Some((element, manager, id)) = current {
            element.replace(page.clone());
            if let Err(error) = unsafe { manager.UpdateUIElement(id) } {
                log(&format!("updating the candidate list element failed: {error}"));
            }
            return element.is_shown();
        }
        match self.begin_listing(context, page) {
            Ok(listing) => {
                let shown = listing.element.is_shown();
                *state.listing.borrow_mut() = Some(listing);
                shown
            }
            Err(error) => {
                log(&format!("beginning the candidate list element failed: {error}"));
                true
            }
        }
    }

    fn begin_listing(&self, context: &ITfContext, page: &Page) -> Result<Listing> {
        let thread_manager = self.activation(|activation| activation.thread_manager.clone())?;
        let manager: ITfUIElementMgr = thread_manager.cast()?;
        let document = unsafe { context.GetDocumentMgr() }?;
        let element = ComObject::new(CandidateListElement::new(self.to_object(), document, page.clone()));
        let list: ITfCandidateListUIElement = element.to_interface();
        let mut shown = BOOL::from(true);
        let mut id = 0;
        if let Err(error) = unsafe { manager.BeginUIElement(&list, &mut shown, &mut id) } {
            element.detach();
            return Err(error);
        }
        element.set_shown(shown.as_bool());
        Ok(Listing { element, manager, id })
    }

    pub fn candidates_shown(&self, shown: bool) {
        if !shown {
            return self.conceal_candidates();
        }
        let owner = self.state.get().input.borrow().context.clone();
        if let Some(context) = owner
            && let Err(error) = self.request(&context, Edit::Present, TF_ES_READ)
        {
            log(&format!("showing the candidate list again failed: {error}"));
        }
    }

    fn present_candidates(&self, cookie: u32, context: &ITfContext) -> Result<()> {
        let state = self.state.get();
        let composition = state.input.borrow().composition.borrow().clone();
        let element = state.listing.borrow().as_ref().map(|listing| listing.element.clone());
        match (composition, element) {
            (Some(composition), Some(element)) if element.is_shown() => {
                self.draw_candidates(cookie, context, &composition, &element.page())
            }
            _ => Ok(()),
        }
    }

    fn draw_candidates(
        &self,
        cookie: u32,
        context: &ITfContext,
        composition: &ITfComposition,
        page: &Page,
    ) -> Result<()> {
        let state = self.state.get();
        let anchor = text_anchor(cookie, context, composition);
        self.hide_chip();
        if state.candidates.borrow().is_none() {
            let window = CandidateWindow::new(self.factories()?)?;
            *state.candidates.borrow_mut() = Some(window);
        }
        if let Some(window) = state.candidates.borrow().as_ref() {
            window.show(page.clone(), anchor)?;
        }
        self.watch_layout(context)
    }

    fn watch_layout(&self, context: &ITfContext) -> Result<()> {
        let state = self.state.get();
        let watched = state.layout_watch.borrow().as_ref().map(|watch| watch.context.clone());
        if watched.as_ref() == Some(context) {
            return Ok(());
        }
        self.unwatch_layout();
        let sink: IUnknown = self.to_interface();
        let cookie = unsafe { context.cast::<ITfSource>()?.AdviseSink(&ITfTextLayoutSink::IID, &sink) }?;
        *state.layout_watch.borrow_mut() = Some(LayoutWatch {
            context: context.clone(),
            cookie,
        });
        Ok(())
    }

    fn unwatch_layout(&self) {
        let Some(watch) = self.state.get().layout_watch.borrow_mut().take() else {
            return;
        };
        if let Ok(source) = watch.context.cast::<ITfSource>() {
            let _ = unsafe { source.UnadviseSink(watch.cookie) };
        }
    }

    fn conceal_candidates(&self) {
        if let Some(window) = self.state.get().candidates.borrow().as_ref() {
            window.hide();
        }
        self.unwatch_layout();
    }

    fn hide_candidates(&self) {
        self.conceal_candidates();
        let listing = self.state.get().listing.borrow_mut().take();
        if let Some(listing) = listing {
            listing.element.detach();
            if let Err(error) = unsafe { listing.manager.EndUIElement(listing.id) } {
                log(&format!("ending the candidate list element failed: {error}"));
            }
        }
    }

    fn reposition_candidates(&self, cookie: u32, context: &ITfContext) -> Result<()> {
        let state = self.state.get();
        let Some(composition) = state.input.borrow().composition.borrow().clone() else {
            return Ok(());
        };
        let anchor = text_anchor(cookie, context, &composition);
        match (state.candidates.borrow().as_ref(), anchor) {
            (Some(window), Some(anchor)) => window.reposition(anchor),
            _ => Ok(()),
        }
    }
}

fn select(context: &ITfContext, cookie: u32, range: ITfRange) -> Result<()> {
    let mut selection = TF_SELECTION {
        range: ManuallyDrop::new(Some(range)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_NONE,
            fInterimChar: false.into(),
        },
    };
    let result = unsafe { context.SetSelection(cookie, slice::from_ref(&selection)) };
    unsafe { ManuallyDrop::drop(&mut selection.range) };
    result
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

fn text_anchor(cookie: u32, context: &ITfContext, composition: &ITfComposition) -> Option<RECT> {
    anchor(cookie, context, unsafe { composition.GetRange() }.ok())
}

impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, thread_manager: Ref<ITfThreadMgr>, client_id: u32) -> Result<()> {
        guard(|| {
            server::ensure_running();
            self.shows_chip_on_focus();
            let thread_manager = thread_manager.ok()?.clone();
            let keystrokes: ITfKeystrokeMgr = thread_manager.cast()?;
            let key_sink: ITfKeyEventSink = self.to_interface();
            let sink: IUnknown = self.to_interface();
            let (input_attribute, focus_cookie, thread_cookie) = unsafe {
                let categories: ITfCategoryMgr = CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
                let input_attribute = categories.RegisterGUID(&display_attribute::INPUT)?;
                keystrokes.AdviseKeyEventSink(client_id, &key_sink, true)?;
                let source: ITfSource = thread_manager.cast()?;
                (
                    input_attribute,
                    source.AdviseSink(&ITfThreadFocusSink::IID, &sink)?,
                    source.AdviseSink(&ITfThreadMgrEventSink::IID, &sink)?,
                )
            };
            let compartments: ITfCompartmentMgr = thread_manager.cast()?;
            let open = Compartment::watch(&compartments, &GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, &sink)?;
            let conversion = Compartment::watch(&compartments, &GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, &sink)?;
            let indicator = self
                .add_indicator(&thread_manager)
                .inspect_err(|error| log(&format!("adding the tray indicator failed: {error}")))
                .ok();
            *self.state.get().activation.borrow_mut() = Some(Activation {
                thread_manager,
                client_id,
                input_attribute,
                focus_cookie,
                thread_cookie,
                open,
                conversion,
                indicator,
            });
            self.adopt_compartments()
        })
    }

    fn Deactivate(&self) -> Result<()> {
        guard(|| {
            let state = self.state.get();
            self.hide_candidates();
            state.candidates.borrow_mut().take();
            state.chip.borrow_mut().take();
            state.notice.borrow_mut().take();
            state.allowed_context.borrow_mut().take();
            state.engine.borrow_mut().reset();
            state.input.replace(Rc::default());
            let Some(activation) = state.activation.borrow_mut().take() else {
                return Ok(());
            };
            if let Some(indicator) = &activation.indicator {
                indicator.detach();
                let item: ITfLangBarItemButton = indicator.to_interface();
                if let Ok(items) = activation.thread_manager.cast::<ITfLangBarItemMgr>() {
                    let _ = unsafe { items.RemoveItem(&item) };
                }
            }
            let compartments = activation.open.unwatch().and(activation.conversion.unwatch());
            unsafe {
                let source: ITfSource = activation.thread_manager.cast()?;
                let focus = source
                    .UnadviseSink(activation.focus_cookie)
                    .and(source.UnadviseSink(activation.thread_cookie));
                let keystrokes: ITfKeystrokeMgr = activation.thread_manager.cast()?;
                keystrokes
                    .UnadviseKeyEventSink(activation.client_id)
                    .and(focus)
                    .and(compartments)
            }
        })
    }
}

impl ITfTextInputProcessorEx_Impl for TextService_Impl {
    fn ActivateEx(&self, thread_manager: Ref<ITfThreadMgr>, client_id: u32, _flags: u32) -> Result<()> {
        self.Activate(thread_manager, client_id)
    }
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
            let mut engine = self.state.get().engine.borrow_mut();
            let previous = engine.snapshot().mode;
            let result = if engine.pastes(&key) {
                engine.paste(&clipboard::text().unwrap_or_default())
            } else {
                engine.process_key(&key)
            };
            self.adopt_settings(&mut engine);
            let snapshot = engine.snapshot();
            let mode = snapshot.mode;
            let edit = Edit::Update {
                committed: result.committed.encode_utf16().collect(),
                preedit: snapshot.preedit.to_string().encode_utf16().collect(),
                page: snapshot.candidates.as_ref().and_then(Page::new),
                notice: result.error.as_ref().map(|error| notice::text(&error.to_string())),
            };
            drop(engine);
            if !result.consumed {
                return Ok(false.into());
            }
            if let Some(error) = &result.error {
                log(&format!("dictionary request failed: {error}"));
                server::ensure_running();
            }
            if let Err(error) = self.request(context.ok()?, edit, TF_ES_READWRITE) {
                log(&format!("update failed: {error}"));
            }
            if mode != previous {
                self.mode_changed(context.as_ref());
            }
            Ok(true.into())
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

impl ITfCompositionSink_Impl for TextService_Impl {
    fn OnCompositionTerminated(&self, cookie: u32, composition: Ref<ITfComposition>) -> Result<()> {
        guard(|| {
            let state = self.state.get();
            let input = state.input.borrow().clone();
            let ended = composition.ok()?;
            if !input
                .composition
                .borrow()
                .as_ref()
                .is_some_and(|active| same(active, ended))
            {
                return Ok(());
            }
            input.composition.borrow_mut().take();
            state.input.replace(Rc::new(Input {
                context: input.context.clone(),
                ..Input::default()
            }));
            self.hide_candidates();
            state.engine.borrow_mut().reset();
            unsafe { ended.GetRange()?.SetText(cookie, 0, &[]) }
        })
    }
}

impl ITfTextLayoutSink_Impl for TextService_Impl {
    fn OnLayoutChange(&self, context: Ref<ITfContext>, _code: TfLayoutCode, _view: Ref<ITfContextView>) -> Result<()> {
        guard(|| {
            let context = context.ok()?;
            let input = self.state.get().input.borrow().clone();
            if input.context.as_ref().is_some_and(|owner| same(owner, context)) {
                self.request(context, Edit::Reposition, TF_ES_READ)?;
            }
            Ok(())
        })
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

#[implement(ITfEditSession, Agile = false)]
struct Session {
    service: ComObject<TextService>,
    input: ThreadBound<Rc<Input>>,
    context: ThreadBound<ITfContext>,
    edit: Edit,
}

impl ITfEditSession_Impl for Session_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        guard(|| {
            let context = self.context.get();
            let input = self.input.get();
            let current = Rc::ptr_eq(input, &self.service.state.get().input.borrow());
            if !current && !matches!(self.edit, Edit::Update { .. } | Edit::Clear) {
                return Ok(());
            }
            let result = match &self.edit {
                Edit::Update {
                    committed,
                    preedit,
                    page,
                    notice,
                } => {
                    let updated = self
                        .service
                        .update(cookie, context, input, committed, preedit, page.as_ref());
                    if current
                        && let Some(notice) = notice
                        && let Err(error) = self.service.show_notice(cookie, context, notice)
                    {
                        log(&format!("showing a notice failed: {error}"));
                    }
                    updated
                }
                Edit::Clear => self.service.update(cookie, context, input, &[], &[], None),
                Edit::Reposition => self.service.reposition_candidates(cookie, context),
                Edit::Present => self.service.present_candidates(cookie, context),
                Edit::Inspect { chip } => self.service.inspect(cookie, context, *chip),
                Edit::Notify(text) => self.service.show_notice(cookie, context, text),
            };
            result.inspect_err(|error| log(&format!("edit session failed: {error}")))
        })
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::{
        Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_A, VK_KANJI},
        TextServices::{
            IS_DEFAULT, IS_NUMERIC_PIN, IS_PASSWORD, ITextStoreACP, InputScope, TF_CLUIE_SELECTION, TF_CLUIE_STRING,
            TF_POPF_ALL,
        },
    };

    use super::*;
    use crate::{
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
                focus_cookie: unsafe { source.AdviseSink(&ITfThreadFocusSink::IID, &sink) }.unwrap(),
                thread_cookie: unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &sink) }.unwrap(),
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
