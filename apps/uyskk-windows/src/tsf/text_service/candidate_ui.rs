use super::*;

pub(super) struct LayoutWatch {
    context: ITfContext,
    _watch: Subscription,
}

pub(super) struct Listing {
    element: ComObject<CandidateListElement>,
    manager: ITfUIElementMgr,
    id: u32,
}

impl TextService_Impl {
    pub(super) fn show_candidates(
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

    pub(super) fn announce(&self, context: &ITfContext, page: &Page) -> bool {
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
        let list: ITfCandidateListUIElementBehavior = element.to_interface();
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

    pub fn choose(&self, choice: Choice) -> bool {
        let owner = self.state.get().input.borrow().context.clone();
        owner.is_some_and(|context| self.drive(&context, |engine| engine.choose(choice)))
    }

    pub(super) fn present_candidates(&self, cookie: u32, context: &ITfContext) -> Result<()> {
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
        let style = state.view.borrow().style.clone();
        let current = state
            .candidates
            .borrow()
            .as_ref()
            .map(|window| *window.style() == style);
        if current != Some(true) {
            let window = CandidateWindow::new(self.factories()?, style)?;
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
        let watch = Subscription::new(&context.cast()?, &ITfTextLayoutSink::IID, &sink)?;
        *state.layout_watch.borrow_mut() = Some(LayoutWatch {
            context: context.clone(),
            _watch: watch,
        });
        Ok(())
    }

    fn unwatch_layout(&self) {
        let watch = self.state.get().layout_watch.borrow_mut().take();
        drop(watch);
    }

    fn conceal_candidates(&self) {
        if let Some(window) = self.state.get().candidates.borrow().as_ref() {
            window.hide();
        }
        self.unwatch_layout();
    }

    pub(super) fn hide_candidates(&self) {
        self.conceal_candidates();
        let listing = self.state.get().listing.borrow_mut().take();
        if let Some(listing) = listing {
            listing.element.detach();
            if let Err(error) = unsafe { listing.manager.EndUIElement(listing.id) } {
                log(&format!("ending the candidate list element failed: {error}"));
            }
        }
    }

    pub(super) fn reposition_candidates(&self, cookie: u32, context: &ITfContext) -> Result<()> {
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
fn text_anchor(cookie: u32, context: &ITfContext, composition: &ITfComposition) -> Option<RECT> {
    anchor(cookie, context, unsafe { composition.GetRange() }.ok())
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
