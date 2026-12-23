use super::*;

pub(super) enum Edit {
    Update {
        committed: Vec<u16>,
        preedit: Vec<u16>,
        caret: usize,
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
impl TextService_Impl {
    pub(super) fn request(
        &self,
        context: &ITfContext,
        edit: Edit,
        access: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
    ) -> Result<()> {
        self.request_as(context, edit, TF_ES_ASYNCDONTCARE | access)
    }

    pub(super) fn request_as(
        &self,
        context: &ITfContext,
        edit: Edit,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
    ) -> Result<()> {
        let input = self.state.get().input.borrow().clone();
        self.request_for(context, edit, flags, input)
    }

    pub(super) fn request_for(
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
}
#[implement(ITfEditSession, Agile = false)]
pub(super) struct Session {
    pub(super) service: ComObject<TextService>,
    pub(super) input: ThreadBound<Rc<Input>>,
    pub(super) context: ThreadBound<ITfContext>,
    pub(super) edit: Edit,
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
                    caret,
                    page,
                    notice,
                } => {
                    let updated =
                        self.service
                            .update(cookie, context, input, committed, (preedit, *caret), page.as_ref());
                    if current
                        && let Some(notice) = notice
                        && let Err(error) = self.service.show_notice(cookie, context, notice)
                    {
                        log(&format!("showing a notice failed: {error}"));
                    }
                    updated
                }
                Edit::Clear => self.service.update(cookie, context, input, &[], (&[], 0), None),
                Edit::Reposition => self.service.reposition_candidates(cookie, context),
                Edit::Present => self.service.present_candidates(cookie, context),
                Edit::Inspect { chip } => self.service.inspect(cookie, context, *chip),
                Edit::Notify(text) => self.service.show_notice(cookie, context, text),
            };
            result.inspect_err(|error| log(&format!("edit session failed: {error}")))
        })
    }
}
