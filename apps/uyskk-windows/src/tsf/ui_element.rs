use std::cell::{Cell, RefCell};

use uyskk_core::Choice;
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, E_UNEXPECTED},
        UI::TextServices::{
            ITfCandidateListUIElement_Impl, ITfCandidateListUIElementBehavior, ITfCandidateListUIElementBehavior_Impl,
            ITfDocumentMgr, ITfUIElement_Impl, TF_CLUIE_COUNT, TF_CLUIE_CURRENTPAGE, TF_CLUIE_DOCUMENTMGR,
            TF_CLUIE_PAGEINDEX, TF_CLUIE_SELECTION, TF_CLUIE_STRING,
        },
    },
    core::{BOOL, BSTR, ComObject, Error, GUID, Result, implement},
};

use super::TextService;
use crate::{guard, identity::DESCRIPTION, thread_bound::ThreadBound, ui::candidates::Page};

const ELEMENT: GUID = GUID::from_u128(0xbec1de67_f84a_4c8e_850f_9e81d0ce2878);
const EVERYTHING: u32 = TF_CLUIE_DOCUMENTMGR
    | TF_CLUIE_COUNT
    | TF_CLUIE_SELECTION
    | TF_CLUIE_STRING
    | TF_CLUIE_PAGEINDEX
    | TF_CLUIE_CURRENTPAGE;

fn selection(page: &Page) -> u32 {
    page.rows.iter().position(|row| row.selected).unwrap_or(0) as u32
}

fn changes(old: &Page, new: &Page) -> u32 {
    let texts = |page: &Page| page.rows.iter().map(|row| row.text.clone()).collect::<Vec<_>>();
    let mut flags = 0;
    if old.rows.len() != new.rows.len() {
        flags |= TF_CLUIE_COUNT;
    }
    if texts(old) != texts(new) {
        flags |= TF_CLUIE_STRING;
    }
    if selection(old) != selection(new) {
        flags |= TF_CLUIE_SELECTION;
    }
    flags
}

struct State {
    service: RefCell<Option<ComObject<TextService>>>,
    document: ITfDocumentMgr,
    page: RefCell<Page>,
    updated: Cell<u32>,
    shown: Cell<bool>,
}

#[implement(ITfCandidateListUIElementBehavior, Agile = false)]
pub struct CandidateListElement {
    state: ThreadBound<State>,
}

impl CandidateListElement {
    pub fn new(service: ComObject<TextService>, document: ITfDocumentMgr, page: Page) -> Self {
        Self {
            state: ThreadBound::new(State {
                service: RefCell::new(Some(service)),
                document,
                page: RefCell::new(page),
                updated: Cell::new(EVERYTHING),
                shown: Cell::new(true),
            }),
        }
    }
}

impl CandidateListElement_Impl {
    pub fn replace(&self, page: Page) {
        let state = self.state.get();
        let previous = state.page.replace(page);
        state.updated.set(changes(&previous, &state.page.borrow()));
    }

    pub fn page(&self) -> Page {
        self.state.get().page.borrow().clone()
    }

    pub fn is_shown(&self) -> bool {
        self.state.get().shown.get()
    }

    pub fn set_shown(&self, shown: bool) {
        self.state.get().shown.set(shown);
    }

    pub fn detach(&self) {
        self.state.get().service.borrow_mut().take();
    }

    fn choose(&self, choice: Choice) -> Result<()> {
        let service = self.state.get().service.borrow().clone();
        match service {
            Some(service) if service.choose(choice) => Ok(()),
            _ => Err(E_UNEXPECTED.into()),
        }
    }
}

impl ITfUIElement_Impl for CandidateListElement_Impl {
    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::from(format!("{DESCRIPTION} candidate list")))
    }

    fn GetGUID(&self) -> Result<GUID> {
        Ok(ELEMENT)
    }

    fn Show(&self, show: BOOL) -> Result<()> {
        guard(|| {
            let state = self.state.get();
            let shown = show.as_bool();
            let service = state.service.borrow().clone();
            if state.shown.replace(shown) != shown
                && let Some(service) = service
            {
                service.candidates_shown(shown);
            }
            Ok(())
        })
    }

    fn IsShown(&self) -> Result<BOOL> {
        guard(|| Ok(self.is_shown().into()))
    }
}

impl ITfCandidateListUIElement_Impl for CandidateListElement_Impl {
    fn GetUpdatedFlags(&self) -> Result<u32> {
        guard(|| Ok(self.state.get().updated.get()))
    }

    fn GetDocumentMgr(&self) -> Result<ITfDocumentMgr> {
        guard(|| Ok(self.state.get().document.clone()))
    }

    fn GetCount(&self) -> Result<u32> {
        guard(|| Ok(self.state.get().page.borrow().rows.len() as u32))
    }

    fn GetSelection(&self) -> Result<u32> {
        guard(|| Ok(selection(&self.state.get().page.borrow())))
    }

    fn GetString(&self, index: u32) -> Result<BSTR> {
        guard(|| {
            let page = self.state.get().page.borrow();
            let row = page.rows.get(index as usize).ok_or(Error::from(E_INVALIDARG))?;
            Ok(BSTR::from(row.text.as_str()))
        })
    }

    fn GetPageIndex(&self, index: *mut u32, size: u32, count: *mut u32) -> Result<()> {
        let count = unsafe { count.as_mut() }.ok_or(Error::from(E_POINTER))?;
        *count = 1;
        if size > 0
            && let Some(first) = unsafe { index.as_mut() }
        {
            *first = 0;
        }
        Ok(())
    }

    fn SetPageIndex(&self, _index: *const u32, _count: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCurrentPage(&self) -> Result<u32> {
        Ok(0)
    }
}

impl ITfCandidateListUIElementBehavior_Impl for CandidateListElement_Impl {
    fn SetSelection(&self, index: u32) -> Result<()> {
        guard(|| {
            let row = index as usize;
            if row >= self.state.get().page.borrow().rows.len() {
                return Err(E_INVALIDARG.into());
            }
            self.choose(Choice::Row(row))
        })
    }

    fn Finalize(&self) -> Result<()> {
        guard(|| self.choose(Choice::Commit))
    }

    fn Abort(&self) -> Result<()> {
        guard(|| self.choose(Choice::Cancel))
    }
}

#[cfg(test)]
pub mod testing {
    use windows::{
        Win32::{
            Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK},
            System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx},
            UI::TextServices::{
                CLSID_TF_ThreadMgr, ITfCandidateListUIElement, ITfSource, ITfThreadMgr, ITfUIElementMgr,
                ITfUIElementSink, ITfUIElementSink_Impl,
            },
        },
        core::{IUnknown, Interface},
    };

    use super::*;
    use crate::ui::candidates::Row;

    pub fn page(texts: &[&str], selected: usize) -> Page {
        let rows = texts.iter().enumerate().map(|(index, text)| Row {
            label: None,
            text: (*text).to_owned(),
            annotation: Some("note".to_owned()),
            selected: index == selected,
        });
        Page {
            rows: rows.collect(),
            position: selected + 5,
            total: 20,
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Seen {
        pub flags: u32,
        pub strings: Vec<String>,
        pub selection: u32,
    }

    pub type Event = (&'static str, Option<Seen>);

    pub struct Watch {
        manager: ITfUIElementMgr,
        show: bool,
        pub events: RefCell<Vec<Event>>,
    }

    #[implement(ITfUIElementSink, Agile = false)]
    pub struct Sink(pub ThreadBound<Watch>);

    impl Sink_Impl {
        fn read(&self, id: u32) -> Option<Seen> {
            let element = unsafe { self.0.get().manager.GetUIElement(id) }.ok()?;
            let list: ITfCandidateListUIElement = element.cast().ok()?;
            unsafe {
                let count = list.GetCount().ok()?;
                Some(Seen {
                    flags: list.GetUpdatedFlags().ok()?,
                    strings: (0..count)
                        .map(|index| String::from_utf16_lossy(&list.GetString(index).unwrap()))
                        .collect(),
                    selection: list.GetSelection().ok()?,
                })
            }
        }
    }

    impl ITfUIElementSink_Impl for Sink_Impl {
        fn BeginUIElement(&self, id: u32, show: *mut BOOL) -> Result<()> {
            let watch = self.0.get();
            unsafe { *show = watch.show.into() };
            watch.events.borrow_mut().push(("begin", self.read(id)));
            Ok(())
        }

        fn UpdateUIElement(&self, id: u32) -> Result<()> {
            self.0.get().events.borrow_mut().push(("update", self.read(id)));
            Ok(())
        }

        fn EndUIElement(&self, _id: u32) -> Result<()> {
            self.0.get().events.borrow_mut().push(("end", None));
            Ok(())
        }
    }

    pub fn thread_manager() -> (ITfThreadMgr, u32) {
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!([S_OK, S_FALSE, RPC_E_CHANGED_MODE].contains(&initialized));
        let manager: ITfThreadMgr =
            unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let client_id = unsafe { manager.Activate() }.unwrap();
        (manager, client_id)
    }

    pub fn watch(manager: &ITfThreadMgr, show: bool) -> ComObject<Sink> {
        let sink = ComObject::new(Sink(ThreadBound::new(Watch {
            manager: manager.cast().unwrap(),
            show,
            events: RefCell::new(Vec::new()),
        })));
        let source: ITfSource = manager.cast().unwrap();
        let unknown: IUnknown = sink.to_interface();
        unsafe { source.AdviseSink(&ITfUIElementSink::IID, &unknown) }.unwrap();
        sink
    }

    pub fn seen(flags: u32, strings: &[&str], selection: u32) -> Option<Seen> {
        Some(Seen {
            flags,
            strings: strings.iter().map(|text| (*text).to_owned()).collect(),
            selection,
        })
    }
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::UI::TextServices::{ITfUIElement, ITfUIElementMgr},
        core::Interface,
    };

    use super::{
        testing::{page, seen, thread_manager, watch},
        *,
    };

    #[test]
    fn says_what_changed_between_pages() {
        let first = page(&["a", "b", "c"], 0);
        assert_eq!(changes(&first, &first), 0);
        assert_eq!(changes(&first, &page(&["a", "b", "c"], 2)), TF_CLUIE_SELECTION);
        assert_eq!(changes(&first, &page(&["d", "e", "f"], 0)), TF_CLUIE_STRING);
        assert_eq!(
            changes(&first, &page(&["d", "e"], 1)),
            TF_CLUIE_COUNT | TF_CLUIE_STRING | TF_CLUIE_SELECTION
        );
    }

    #[test]
    fn an_application_reads_the_page_it_is_told_about() {
        let (manager, _) = thread_manager();
        let sink = watch(&manager, false);
        let service = ComObject::new(TextService::new());
        let document = unsafe { manager.CreateDocumentMgr() }.unwrap();
        let element = ComObject::new(CandidateListElement::new(
            service,
            document.clone(),
            page(&["漢字", "感じ", "幹事"], 0),
        ));
        let list: ITfCandidateListUIElementBehavior = element.to_interface();
        let ui: ITfUIElementMgr = manager.cast().unwrap();

        let mut show = BOOL::from(true);
        let mut id = 0;
        unsafe { ui.BeginUIElement(&list, &mut show, &mut id) }.unwrap();
        assert!(!show.as_bool());
        element.replace(page(&["漢字", "感じ", "幹事"], 1));
        unsafe { ui.UpdateUIElement(id) }.unwrap();
        element.replace(page(&["監事", "完治"], 0));
        unsafe { ui.UpdateUIElement(id) }.unwrap();
        unsafe { ui.EndUIElement(id) }.unwrap();

        let events = sink.0.get().events.borrow().clone();
        let everything_changed = TF_CLUIE_COUNT | TF_CLUIE_STRING | TF_CLUIE_SELECTION;
        let expected = [
            ("begin", seen(EVERYTHING, &["漢字", "感じ", "幹事"], 0)),
            ("update", seen(TF_CLUIE_SELECTION, &["漢字", "感じ", "幹事"], 1)),
            ("update", seen(everything_changed, &["監事", "完治"], 0)),
            ("end", None),
        ];
        assert_eq!(events, expected);
        assert_eq!(unsafe { list.GetDocumentMgr() }.unwrap(), document);
    }

    #[test]
    fn the_list_is_one_page_that_cannot_be_divided() {
        let (manager, _) = thread_manager();
        let document = unsafe { manager.CreateDocumentMgr() }.unwrap();
        let service = ComObject::new(TextService::new());
        let element = ComObject::new(CandidateListElement::new(service, document, page(&["a", "b"], 1)));
        let list: ITfCandidateListUIElementBehavior = element.to_interface();
        let mut index = [9, 9];
        let mut count = 0;
        unsafe {
            list.GetPageIndex(&mut index, &mut count).unwrap();
            assert_eq!((index, count), ([0, 9], 1));
            count = 0;
            list.GetPageIndex(&mut [], &mut count).unwrap();
            assert_eq!(count, 1);
            assert_eq!(list.GetCurrentPage().unwrap(), 0);
            assert_eq!(list.SetPageIndex(&index).unwrap_err().code(), E_NOTIMPL);
            assert_eq!(list.GetString(2).unwrap_err().code(), E_INVALIDARG);
            let base: ITfUIElement = list.cast().unwrap();
            assert_eq!(base.GetGUID().unwrap(), ELEMENT);
            assert_eq!(
                base.GetDescription().unwrap(),
                format!("{DESCRIPTION} candidate list").as_str()
            );
            assert!(base.IsShown().unwrap().as_bool());
            base.Show(false).unwrap();
            assert!(!base.IsShown().unwrap().as_bool());
        }
    }

    #[test]
    fn a_choice_that_the_service_does_not_take_is_refused() {
        let (manager, _) = thread_manager();
        let document = unsafe { manager.CreateDocumentMgr() }.unwrap();
        let service = ComObject::new(TextService::new());
        let element = ComObject::new(CandidateListElement::new(service, document, page(&["a", "b"], 1)));
        let list: ITfCandidateListUIElementBehavior = element.to_interface();
        unsafe {
            assert_eq!(list.SetSelection(2).unwrap_err().code(), E_INVALIDARG);
            assert_eq!(list.SetSelection(0).unwrap_err().code(), E_UNEXPECTED);
            assert_eq!(list.Finalize().unwrap_err().code(), E_UNEXPECTED);
            element.detach();
            assert_eq!(list.Abort().unwrap_err().code(), E_UNEXPECTED);
        }
    }
}
