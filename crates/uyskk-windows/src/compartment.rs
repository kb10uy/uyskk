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

#[derive(Clone)]
pub struct Compartment {
    compartment: ITfCompartment,
    cookie: u32,
}

impl Compartment {
    pub fn watch(manager: &ITfCompartmentMgr, id: &GUID, sink: &IUnknown) -> Result<Self> {
        unsafe {
            let compartment = manager.GetCompartment(id)?;
            let source: ITfSource = compartment.cast()?;
            let cookie = source.AdviseSink(&ITfCompartmentEventSink::IID, sink)?;
            Ok(Self { compartment, cookie })
        }
    }

    pub fn read(&self) -> u32 {
        unsafe { self.compartment.GetValue() }
            .ok()
            .and_then(|value| i32::try_from(&value).ok())
            .unwrap_or(0) as u32
    }

    pub fn write(&self, client_id: u32, value: u32) -> Result<()> {
        if self.read() == value {
            return Ok(());
        }
        unsafe { self.compartment.SetValue(client_id, &VARIANT::from(value as i32)) }
    }

    pub fn unwatch(&self) -> Result<()> {
        unsafe { self.compartment.cast::<ITfSource>()?.UnadviseSink(self.cookie) }
    }
}
