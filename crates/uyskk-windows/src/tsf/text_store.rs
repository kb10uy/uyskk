use std::{
    cell::{Cell, RefCell},
    ptr, slice,
};

use windows::{
    Win32::{
        Foundation::{E_NOTIMPL, HWND, POINT, RECT},
        System::Com::{CoTaskMemAlloc, FORMATETC, IDataObject},
        System::Variant::VARIANT,
        UI::TextServices::{
            GUID_PROP_INPUTSCOPE, ITextStoreACP, ITextStoreACP_Impl, ITextStoreACPSink, ITfInputScope,
            ITfInputScope_Impl, InputScope, TEXT_STORE_LOCK_FLAGS, TS_ATTRVAL, TS_E_SYNCHRONOUS, TS_LF_SYNC,
            TS_RUNINFO, TS_SELECTION_ACP, TS_STATUS, TS_TEXTCHANGE,
        },
    },
    core::{BOOL, BSTR, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement},
};

use crate::thread_bound::ThreadBound;

#[implement(ITfInputScope)]
struct Scopes(Vec<InputScope>);

impl ITfInputScope_Impl for Scopes_Impl {
    fn GetInputScopes(&self, scopes: *mut *mut InputScope, count: *mut u32) -> Result<()> {
        unsafe {
            let copy: *mut InputScope = CoTaskMemAlloc(size_of_val(self.0.as_slice())).cast();
            ptr::copy_nonoverlapping(self.0.as_ptr(), copy, self.0.len());
            *scopes = copy;
            *count = self.0.len() as u32;
        }
        Ok(())
    }

    fn GetPhrase(&self, _phrases: *mut *mut BSTR, _count: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetRegularExpression(&self) -> Result<BSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetSRGS(&self) -> Result<BSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetXML(&self) -> Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
}

#[derive(Default)]
pub struct Document {
    sink: RefCell<Option<ITextStoreACPSink>>,
    asked_for_scope: Cell<bool>,
    pub scopes: RefCell<Vec<InputScope>>,
    pub refuses_synchronous_locks: Cell<bool>,
    pub locks: Cell<u32>,
}

#[implement(ITextStoreACP, Agile = false)]
pub struct Store(pub ThreadBound<Document>);

impl Store {
    pub fn new(scopes: &[InputScope]) -> Self {
        let document = Document::default();
        *document.scopes.borrow_mut() = scopes.to_vec();
        Self(ThreadBound::new(document))
    }
}

impl Store_Impl {
    fn ask(&self, count: u32, attributes: *const GUID) -> Result<()> {
        let attributes = unsafe { slice::from_raw_parts(attributes, count as usize) };
        self.0
            .get()
            .asked_for_scope
            .set(attributes.contains(&GUID_PROP_INPUTSCOPE));
        Ok(())
    }
}

impl ITextStoreACP_Impl for Store_Impl {
    fn AdviseSink(&self, _id: *const GUID, sink: Ref<IUnknown>, _mask: u32) -> Result<()> {
        *self.0.get().sink.borrow_mut() = Some(sink.ok()?.cast()?);
        Ok(())
    }

    fn UnadviseSink(&self, _sink: Ref<IUnknown>) -> Result<()> {
        self.0.get().sink.borrow_mut().take();
        Ok(())
    }

    fn RequestLock(&self, flags: u32) -> Result<HRESULT> {
        let document = self.0.get();
        if document.refuses_synchronous_locks.get() && flags & TS_LF_SYNC != 0 {
            return Ok(TS_E_SYNCHRONOUS);
        }
        document.locks.set(document.locks.get() + 1);
        let sink = document.sink.borrow().clone();
        let granted = sink.map(|sink| unsafe { sink.OnLockGranted(TEXT_STORE_LOCK_FLAGS(flags)) });
        Ok(granted
            .transpose()
            .map_or_else(|error: Error| error.code(), |_| HRESULT(0)))
    }

    fn GetStatus(&self) -> Result<TS_STATUS> {
        Ok(TS_STATUS::default())
    }

    fn QueryInsert(
        &self,
        start: i32,
        end: i32,
        _length: u32,
        result_start: *mut i32,
        result_end: *mut i32,
    ) -> Result<()> {
        unsafe {
            *result_start = start;
            *result_end = end;
        }
        Ok(())
    }

    fn GetSelection(&self, _index: u32, count: u32, selection: *mut TS_SELECTION_ACP, fetched: *mut u32) -> Result<()> {
        unsafe {
            *fetched = count.min(1);
            if count > 0 {
                *selection = TS_SELECTION_ACP::default();
            }
        }
        Ok(())
    }

    fn SetSelection(&self, _count: u32, _selection: *const TS_SELECTION_ACP) -> Result<()> {
        Ok(())
    }

    fn GetText(
        &self,
        start: i32,
        _end: i32,
        _plain: PWSTR,
        _plain_requested: u32,
        plain_returned: *mut u32,
        _runs: *mut TS_RUNINFO,
        _runs_requested: u32,
        runs_returned: *mut u32,
        next: *mut i32,
    ) -> Result<()> {
        unsafe {
            *plain_returned = 0;
            *runs_returned = 0;
            *next = start;
        }
        Ok(())
    }

    fn SetText(&self, _flags: u32, _start: i32, _end: i32, _text: &PCWSTR, _length: u32) -> Result<TS_TEXTCHANGE> {
        Err(E_NOTIMPL.into())
    }

    fn GetFormattedText(&self, _start: i32, _end: i32) -> Result<IDataObject> {
        Err(E_NOTIMPL.into())
    }

    fn GetEmbedded(&self, _position: i32, _service: *const GUID, _id: *const GUID) -> Result<IUnknown> {
        Err(E_NOTIMPL.into())
    }

    fn QueryInsertEmbedded(&self, _service: *const GUID, _format: *const FORMATETC) -> Result<BOOL> {
        Ok(false.into())
    }

    fn InsertEmbedded(&self, _flags: u32, _start: i32, _end: i32, _object: Ref<IDataObject>) -> Result<TS_TEXTCHANGE> {
        Err(E_NOTIMPL.into())
    }

    fn InsertTextAtSelection(
        &self,
        _flags: u32,
        _text: &PCWSTR,
        _length: u32,
        _start: *mut i32,
        _end: *mut i32,
        _change: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn InsertEmbeddedAtSelection(
        &self,
        _flags: u32,
        _object: Ref<IDataObject>,
        _start: *mut i32,
        _end: *mut i32,
        _change: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn RequestSupportedAttrs(&self, _flags: u32, count: u32, attributes: *const GUID) -> Result<()> {
        self.ask(count, attributes)
    }

    fn RequestAttrsAtPosition(&self, _position: i32, count: u32, attributes: *const GUID, _flags: u32) -> Result<()> {
        self.ask(count, attributes)
    }

    fn RequestAttrsTransitioningAtPosition(
        &self,
        _position: i32,
        count: u32,
        attributes: *const GUID,
        _flags: u32,
    ) -> Result<()> {
        self.ask(count, attributes)
    }

    fn FindNextAttrTransition(
        &self,
        _start: i32,
        _halt: i32,
        _count: u32,
        _attributes: *const GUID,
        _flags: u32,
        next: *mut i32,
        found: *mut BOOL,
        offset: *mut i32,
    ) -> Result<()> {
        unsafe {
            *next = 0;
            *found = false.into();
            *offset = 0;
        }
        Ok(())
    }

    fn RetrieveRequestedAttrs(&self, count: u32, values: *mut TS_ATTRVAL, fetched: *mut u32) -> Result<()> {
        let document = self.0.get();
        let given = document.asked_for_scope.take() && count > 0;
        if given {
            let scopes: ITfInputScope = Scopes(document.scopes.borrow().clone()).into();
            let value = TS_ATTRVAL {
                idAttr: GUID_PROP_INPUTSCOPE,
                dwOverlapId: 0,
                varValue: VARIANT::from(scopes.cast::<IUnknown>()?),
            };
            unsafe { values.write(value) };
        }
        unsafe { *fetched = given.into() };
        Ok(())
    }

    fn GetEndACP(&self) -> Result<i32> {
        Ok(0)
    }

    fn GetActiveView(&self) -> Result<u32> {
        Ok(0)
    }

    fn GetACPFromPoint(&self, _view: u32, _point: *const POINT, _flags: u32) -> Result<i32> {
        Err(E_NOTIMPL.into())
    }

    fn GetTextExt(&self, _view: u32, _start: i32, _end: i32, _extent: *mut RECT, _clipped: *mut BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetScreenExt(&self, _view: u32) -> Result<RECT> {
        Ok(RECT::default())
    }

    fn GetWnd(&self, _view: u32) -> Result<HWND> {
        Ok(HWND::default())
    }
}
