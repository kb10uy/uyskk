use super::*;

pub(super) struct Activation {
    pub(super) thread_manager: ITfThreadMgr,
    pub(super) client_id: u32,
    pub(super) input_attribute: u32,
    pub(super) _focus: Subscription,
    pub(super) _thread: Subscription,
    pub(super) keystrokes: Option<ITfKeystrokeMgr>,
    pub(super) open: Compartment,
    pub(super) conversion: Compartment,
    pub(super) indicator: Option<ComObject<Indicator>>,
}
impl Drop for Activation {
    fn drop(&mut self) {
        if let Some(indicator) = &self.indicator {
            indicator.detach();
            let item: ITfLangBarItemButton = indicator.to_interface();
            if let Ok(items) = self.thread_manager.cast::<ITfLangBarItemMgr>() {
                let _ = unsafe { items.RemoveItem(&item) };
            }
        }
        if let Some(keys) = &self.keystrokes
            && let Err(error) = unsafe { keys.UnadviseKeyEventSink(self.client_id) }
        {
            log(&format!("removing the key sink failed: {error}"));
        }
    }
}

impl TextService_Impl {
    fn add_indicator(&self, thread_manager: &ITfThreadMgr) -> Result<ComObject<Indicator>> {
        let indicator = ComObject::new(Indicator::new(self.to_object(), self.factories()?));
        let item: ITfLangBarItemButton = indicator.to_interface();
        unsafe { thread_manager.cast::<ITfLangBarItemMgr>()?.AddItem(&item) }?;
        Ok(indicator)
    }
}
impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, thread_manager: Ref<ITfThreadMgr>, client_id: u32) -> Result<()> {
        guard(|| {
            ensure_server_running();
            self.shows_chip_on_focus();
            let thread_manager = thread_manager.ok()?.clone();
            let keystrokes: ITfKeystrokeMgr = thread_manager.cast()?;
            let key_sink: ITfKeyEventSink = self.to_interface();
            let sink: IUnknown = self.to_interface();
            let (input_attribute, focus_cookie, thread_cookie) = unsafe {
                let categories: ITfCategoryMgr = CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
                let input_attribute = categories.RegisterGUID(&display_attribute::INPUT)?;
                let source: ITfSource = thread_manager.cast()?;
                (
                    input_attribute,
                    Subscription::new(&source, &ITfThreadFocusSink::IID, &sink)?,
                    Subscription::new(&source, &ITfThreadMgrEventSink::IID, &sink)?,
                )
            };
            let compartments: ITfCompartmentMgr = thread_manager.cast()?;
            let open = Compartment::watch(&compartments, &GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, &sink)?;
            let conversion = Compartment::watch(&compartments, &GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, &sink)?;
            unsafe { keystrokes.AdviseKeyEventSink(client_id, &key_sink, true) }?;
            let indicator = self
                .add_indicator(&thread_manager)
                .inspect_err(|error| log(&format!("adding the tray indicator failed: {error}")))
                .ok();
            *self.state.get().activation.borrow_mut() = Some(Activation {
                thread_manager,
                client_id,
                input_attribute,
                _focus: focus_cookie,
                _thread: thread_cookie,
                keystrokes: Some(keystrokes),
                open,
                conversion,
                indicator,
            });
            let unset = self.activation(|activation| activation.open.value().is_none())?;
            match self.state.get().view.borrow().initial_mode.filter(|_| unset) {
                Some(mode) => {
                    self.switch_mode(mode, None);
                    Ok(())
                }
                None => self.adopt_compartments(),
            }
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
            let activation = state.activation.borrow_mut().take();
            drop(activation);
            Ok(())
        })
    }
}

impl ITfTextInputProcessorEx_Impl for TextService_Impl {
    fn ActivateEx(&self, thread_manager: Ref<ITfThreadMgr>, client_id: u32, _flags: u32) -> Result<()> {
        self.Activate(thread_manager, client_id)
    }
}
