use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::TextServices::{
            ITfContext, ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfTextInputProcessor_Impl,
            ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfThreadMgr,
        },
    },
    core::{BOOL, GUID, IUnknownImpl, Interface, Ref, Result, implement},
};

use crate::{guard, thread_bound::ThreadBound};

struct Activation {
    thread_manager: ITfThreadMgr,
    client_id: u32,
}

#[derive(Default)]
struct State {
    activation: RefCell<Option<Activation>>,
}

#[implement(ITfTextInputProcessorEx, ITfKeyEventSink, Agile = false)]
pub struct TextService {
    state: ThreadBound<State>,
}

impl TextService {
    pub fn new() -> Self {
        Self {
            state: ThreadBound::new(State::default()),
        }
    }
}

impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, thread_manager: Ref<ITfThreadMgr>, client_id: u32) -> Result<()> {
        guard(|| {
            let thread_manager = thread_manager.ok()?.clone();
            let keystrokes: ITfKeystrokeMgr = thread_manager.cast()?;
            let sink: ITfKeyEventSink = self.to_interface();
            unsafe { keystrokes.AdviseKeyEventSink(client_id, &sink, true) }?;
            *self.state.get().activation.borrow_mut() = Some(Activation {
                thread_manager,
                client_id,
            });
            Ok(())
        })
    }

    fn Deactivate(&self) -> Result<()> {
        guard(|| {
            let Some(activation) = self.state.get().activation.borrow_mut().take() else {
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

    fn OnTestKeyDown(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnTestKeyUp(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnKeyDown(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnKeyUp(&self, _context: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnPreservedKey(&self, _context: Ref<ITfContext>, _id: *const GUID) -> Result<BOOL> {
        Ok(false.into())
    }
}
