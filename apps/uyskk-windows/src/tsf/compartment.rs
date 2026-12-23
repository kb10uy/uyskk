use windows::{
    Win32::{
        System::Variant::VARIANT,
        UI::TextServices::{ITfCompartment, ITfCompartmentEventSink, ITfCompartmentMgr, ITfSource},
    },
    core::{GUID, IUnknown, Interface, Result},
};

pub fn is_set(manager: &ITfCompartmentMgr, id: &GUID) -> bool {
    unsafe {
        manager
            .GetCompartment(id)
            .and_then(|compartment| compartment.GetValue())
    }
    .ok()
    .and_then(|value| i32::try_from(&value).ok())
    .is_some_and(|value| value != 0)
}

pub struct Subscription {
    source: ITfSource,
    cookie: u32,
}

impl Subscription {
    pub fn new(source: &ITfSource, id: &GUID, sink: &IUnknown) -> Result<Self> {
        let cookie = unsafe { source.AdviseSink(id, sink) }?;
        Ok(Self {
            source: source.clone(),
            cookie,
        })
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Err(error) = unsafe { self.source.UnadviseSink(self.cookie) } {
            crate::log(&format!("removing a sink failed: {error}"));
        }
    }
}

#[derive(Clone)]
pub struct Compartment {
    compartment: ITfCompartment,
    _watch: std::rc::Rc<Subscription>,
}

impl Compartment {
    pub fn watch(manager: &ITfCompartmentMgr, id: &GUID, sink: &IUnknown) -> Result<Self> {
        unsafe {
            let compartment = manager.GetCompartment(id)?;
            let source: ITfSource = compartment.cast()?;
            let watch = Subscription::new(&source, &ITfCompartmentEventSink::IID, sink)?;
            Ok(Self {
                compartment,
                _watch: std::rc::Rc::new(watch),
            })
        }
    }

    pub fn value(&self) -> Option<u32> {
        let value = unsafe { self.compartment.GetValue() }.ok()?;
        i32::try_from(&value).ok().map(|value| value as u32)
    }

    pub fn read(&self) -> u32 {
        self.value().unwrap_or(0)
    }

    pub fn write(&self, client_id: u32, value: u32) -> Result<()> {
        if self.read() == value {
            return Ok(());
        }
        unsafe { self.compartment.SetValue(client_id, &VARIANT::from(value as i32)) }
    }
}
