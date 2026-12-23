use super::*;

#[derive(Default)]
pub(super) struct Input {
    pub(super) context: Option<ITfContext>,
    pub(super) composition: RefCell<Option<ITfComposition>>,
}

impl TextService_Impl {
    pub(super) fn follow_context(&self, context: Option<&ITfContext>) {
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
    pub(super) fn update(
        &self,
        cookie: u32,
        context: &ITfContext,
        input: &Rc<Input>,
        committed: &[u16],
        (preedit, caret): (&[u16], usize),
        page: Option<&Page>,
    ) -> Result<()> {
        let state = self.state.get();
        let input_attribute = self.activation(|activation| activation.input_attribute)?;
        let current = Rc::ptr_eq(input, &state.input.borrow());
        let (preedit, caret) = if current { (preedit, caret) } else { (&[][..], 0) };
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
            let back = preedit.len().saturating_sub(caret) as i32;
            if back > 0 {
                let mut shifted = 0;
                range.ShiftStart(cookie, -back, &mut shifted, ptr::null())?;
                range.Collapse(cookie, TF_ANCHOR_START)?;
            }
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
