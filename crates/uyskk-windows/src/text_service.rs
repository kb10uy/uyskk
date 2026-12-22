use std::{cell::RefCell, mem::ManuallyDrop, ptr, slice, sync::Arc};

use uyskk_core::{Config, Engine, InputMode};
use windows::{
    Win32::{
        Foundation::{E_UNEXPECTED, LPARAM, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Variant::VARIANT,
        },
        UI::TextServices::{
            CLSID_TF_CategoryMgr, GUID_PROP_ATTRIBUTE, IEnumTfDisplayAttributeInfo, ITfCategoryMgr, ITfComposition,
            ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextComposition, ITfDisplayAttributeInfo,
            ITfDisplayAttributeProvider, ITfDisplayAttributeProvider_Impl, ITfEditSession, ITfEditSession_Impl,
            ITfInsertAtSelection, ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfRange,
            ITfTextInputProcessor_Impl, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfThreadMgr,
            TF_AE_NONE, TF_ANCHOR_END, TF_ES_ASYNCDONTCARE, TF_ES_READWRITE, TF_IAS_QUERYONLY, TF_SELECTION,
            TF_SELECTIONSTYLE,
        },
    },
    core::{BOOL, ComObject, Error, GUID, IUnknownImpl, Interface, Ref, Result, implement},
};

use crate::{dictionary, display_attribute, guard, key, log, thread_bound::ThreadBound};

struct Activation {
    thread_manager: ITfThreadMgr,
    client_id: u32,
    input_attribute: u32,
}

struct State {
    activation: RefCell<Option<Activation>>,
    engine: RefCell<Engine>,
    composition: RefCell<Option<ITfComposition>>,
}

#[implement(
    ITfTextInputProcessorEx,
    ITfKeyEventSink,
    ITfCompositionSink,
    ITfDisplayAttributeProvider,
    Agile = false
)]
pub struct TextService {
    state: ThreadBound<State>,
}

impl TextService {
    pub fn new() -> Self {
        let mut engine = Engine::new(Arc::new(Config::default()), Arc::new(dictionary::builtin()));
        engine.set_mode(InputMode::Direct);
        Self {
            state: ThreadBound::new(State {
                activation: RefCell::new(None),
                engine: RefCell::new(engine),
                composition: RefCell::new(None),
            }),
        }
    }
}

impl TextService_Impl {
    fn activation<T>(&self, read: impl FnOnce(&Activation) -> T) -> Result<T> {
        let activation = self.state.get().activation.borrow();
        activation.as_ref().map(read).ok_or(Error::from(E_UNEXPECTED))
    }

    fn request_update(&self, context: &ITfContext, committed: &str, preedit: &str) -> Result<()> {
        let client_id = self.activation(|activation| activation.client_id)?;
        let session: ITfEditSession = Update {
            service: self.to_object(),
            context: ThreadBound::new(context.clone()),
            committed: committed.encode_utf16().collect(),
            preedit: preedit.encode_utf16().collect(),
        }
        .into();
        unsafe { context.RequestEditSession(client_id, &session, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE) }?.ok()
    }

    fn apply(&self, cookie: u32, context: &ITfContext, committed: &[u16], preedit: &[u16]) -> Result<()> {
        let state = self.state.get();
        let input_attribute = self.activation(|activation| activation.input_attribute)?;
        let existing = state.composition.borrow().clone();
        let composition = match existing {
            Some(composition) => composition,
            None if committed.is_empty() && preedit.is_empty() => return Ok(()),
            None => self.start_composition(cookie, context)?,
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
                state.composition.borrow_mut().take();
                composition.EndComposition(cookie)?;
            }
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
        *self.state.get().composition.borrow_mut() = Some(composition.clone());
        Ok(composition)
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

impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, thread_manager: Ref<ITfThreadMgr>, client_id: u32) -> Result<()> {
        guard(|| {
            let thread_manager = thread_manager.ok()?.clone();
            let keystrokes: ITfKeystrokeMgr = thread_manager.cast()?;
            let sink: ITfKeyEventSink = self.to_interface();
            let input_attribute = unsafe {
                let categories: ITfCategoryMgr = CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
                categories.RegisterGUID(&display_attribute::INPUT)?
            };
            unsafe { keystrokes.AdviseKeyEventSink(client_id, &sink, true) }?;
            *self.state.get().activation.borrow_mut() = Some(Activation {
                thread_manager,
                client_id,
                input_attribute,
            });
            Ok(())
        })
    }

    fn Deactivate(&self) -> Result<()> {
        guard(|| {
            let state = self.state.get();
            state.engine.borrow_mut().reset();
            state.composition.borrow_mut().take();
            let Some(activation) = state.activation.borrow_mut().take() else {
                return Ok(());
            };
            let keystrokes: ITfKeystrokeMgr = activation.thread_manager.cast()?;
            unsafe { keystrokes.UnadviseKeyEventSink(activation.client_id) }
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

    fn OnTestKeyDown(&self, _context: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard(|| {
            let engine = self.state.get().engine.borrow();
            let consumed = key::from_message(wparam, lparam).is_some_and(|key| engine.would_consume(&key));
            Ok(consumed.into())
        })
    }

    fn OnTestKeyUp(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnKeyDown(&self, context: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard(|| {
            let Some(key) = key::from_message(wparam, lparam) else {
                return Ok(false.into());
            };
            let mut engine = self.state.get().engine.borrow_mut();
            let result = engine.process_key(&key);
            let preedit = engine.snapshot().preedit.to_string();
            drop(engine);
            if !result.consumed {
                return Ok(false.into());
            }
            if let Some(error) = &result.error {
                log(&format!("lookup failed: {error}"));
            }
            if let Err(error) = self.request_update(context.ok()?, &result.committed, &preedit) {
                log(&format!("update failed: {error}"));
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
            if state.composition.borrow_mut().take().is_none() {
                return Ok(());
            }
            state.engine.borrow_mut().reset();
            unsafe { composition.ok()?.GetRange()?.SetText(cookie, 0, &[]) }
        })
    }
}

#[implement(ITfEditSession, Agile = false)]
struct Update {
    service: ComObject<TextService>,
    context: ThreadBound<ITfContext>,
    committed: Vec<u16>,
    preedit: Vec<u16>,
}

impl ITfEditSession_Impl for Update_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        guard(|| {
            self.service
                .apply(cookie, self.context.get(), &self.committed, &self.preedit)
                .inspect_err(|error| log(&format!("edit session failed: {error}")))
        })
    }
}
