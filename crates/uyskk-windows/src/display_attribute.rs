use std::sync::atomic::{AtomicU32, Ordering};

use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, S_FALSE},
        UI::TextServices::{
            IEnumTfDisplayAttributeInfo, IEnumTfDisplayAttributeInfo_Impl, ITfDisplayAttributeInfo,
            ITfDisplayAttributeInfo_Impl, TF_ATTR_INPUT, TF_DISPLAYATTRIBUTE, TF_LS_DOT,
        },
    },
    core::{BSTR, GUID, Result, implement},
};

pub const INPUT: GUID = GUID::from_u128(0x125844b9_04b9_4b93_abe0_d19ffe0be20c);

const COUNT: u32 = 1;

#[implement(ITfDisplayAttributeInfo)]
struct InputAttribute;

impl ITfDisplayAttributeInfo_Impl for InputAttribute_Impl {
    fn GetGUID(&self) -> Result<GUID> {
        Ok(INPUT)
    }

    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::from("uySKK input"))
    }

    fn GetAttributeInfo(&self, attribute: *mut TF_DISPLAYATTRIBUTE) -> Result<()> {
        if attribute.is_null() {
            return Err(E_POINTER.into());
        }
        let input = TF_DISPLAYATTRIBUTE {
            lsStyle: TF_LS_DOT,
            bAttr: TF_ATTR_INPUT,
            ..Default::default()
        };
        unsafe { attribute.write(input) };
        Ok(())
    }

    fn SetAttributeInfo(&self, _attribute: *const TF_DISPLAYATTRIBUTE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Reset(&self) -> Result<()> {
        Ok(())
    }
}

#[implement(IEnumTfDisplayAttributeInfo)]
struct Attributes {
    position: AtomicU32,
}

impl Attributes_Impl {
    fn advance(&self, requested: u32) -> u32 {
        let position = self.position.load(Ordering::Relaxed);
        let advanced = requested.min(COUNT - position);
        self.position.store(position + advanced, Ordering::Relaxed);
        advanced
    }
}

impl IEnumTfDisplayAttributeInfo_Impl for Attributes_Impl {
    fn Clone(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        let position = AtomicU32::new(self.position.load(Ordering::Relaxed));
        Ok(Attributes { position }.into())
    }

    fn Next(&self, count: u32, attributes: *mut Option<ITfDisplayAttributeInfo>, fetched: *mut u32) -> Result<()> {
        if attributes.is_null() {
            return Err(E_POINTER.into());
        }
        let advanced = self.advance(count);
        if advanced == COUNT {
            unsafe { attributes.write(Some(InputAttribute.into())) };
        }
        if !fetched.is_null() {
            unsafe { fetched.write(advanced) };
        }
        if advanced == count { Ok(()) } else { Err(S_FALSE.into()) }
    }

    fn Reset(&self) -> Result<()> {
        self.position.store(0, Ordering::Relaxed);
        Ok(())
    }

    fn Skip(&self, count: u32) -> Result<()> {
        if self.advance(count) == count {
            Ok(())
        } else {
            Err(S_FALSE.into())
        }
    }
}

pub fn enumerate() -> IEnumTfDisplayAttributeInfo {
    let position = AtomicU32::new(0);
    Attributes { position }.into()
}

pub fn find(id: *const GUID) -> Result<ITfDisplayAttributeInfo> {
    if id.is_null() || unsafe { *id } != INPUT {
        return Err(E_INVALIDARG.into());
    }
    Ok(InputAttribute.into())
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::{Foundation::S_OK, UI::TextServices::TF_CT_NONE},
        core::Interface,
    };

    use super::*;

    fn next(attributes: &IEnumTfDisplayAttributeInfo) -> Option<ITfDisplayAttributeInfo> {
        let mut attribute = [None];
        let mut fetched = 0;
        unsafe { attributes.Next(&mut attribute, &mut fetched) }.unwrap();
        assert_eq!(attribute[0].is_some(), fetched == 1);
        attribute[0].take()
    }

    #[test]
    fn enumerates_the_input_attribute_once() {
        let attributes = enumerate();
        let attribute = next(&attributes).unwrap();
        assert_eq!(unsafe { attribute.GetGUID() }, Ok(INPUT));
        assert!(next(&attributes).is_none());

        let copy = unsafe { attributes.Clone() }.unwrap();
        assert!(next(&copy).is_none());

        unsafe { attributes.Reset() }.unwrap();
        assert!(next(&attributes).is_some());
        assert!(next(&copy).is_none());
    }

    #[test]
    fn reports_a_short_skip_as_false() {
        let attributes = enumerate();
        let skip = |count| unsafe { (attributes.vtable().Skip)(attributes.as_raw(), count) };
        assert_eq!(skip(1), S_OK);
        assert_eq!(skip(1), S_FALSE);
        assert!(next(&attributes).is_none());
    }

    #[test]
    fn finds_only_the_input_attribute() {
        assert!(find(&INPUT).is_ok());
        assert!(find(&GUID::zeroed()).is_err());
        assert!(find(std::ptr::null()).is_err());
    }

    #[test]
    fn input_is_a_dotted_underline_in_the_colors_of_the_application() {
        let mut attribute = TF_DISPLAYATTRIBUTE::default();
        unsafe { find(&INPUT).unwrap().GetAttributeInfo(&mut attribute) }.unwrap();
        assert_eq!(attribute.lsStyle, TF_LS_DOT);
        assert_eq!(attribute.bAttr, TF_ATTR_INPUT);
        assert_eq!(attribute.crText.r#type, TF_CT_NONE);
        assert_eq!(attribute.crBk.r#type, TF_CT_NONE);
        assert_eq!(attribute.crLine.r#type, TF_CT_NONE);
    }
}
