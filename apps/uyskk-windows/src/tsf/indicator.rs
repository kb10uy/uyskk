use std::{cell::RefCell, ptr, rc::Rc};

use uyskk_core::InputMode;
use windows::{
    Win32::{
        Foundation::{E_NOTIMPL, E_POINTER, E_UNEXPECTED, POINT, RECT},
        System::Ole::{CONNECT_E_ADVISELIMIT, CONNECT_E_CANNOTCONNECT, CONNECT_E_NOCONNECTION},
        UI::{
            Input::KeyboardAndMouse::GetFocus,
            TextServices::{
                GUID_LBI_INPUTMODE, ITfLangBarItem_Impl, ITfLangBarItemButton, ITfLangBarItemButton_Impl,
                ITfLangBarItemSink, ITfMenu, ITfSource, ITfSource_Impl, TF_LANGBARITEMINFO, TF_LBI_CLK_LEFT,
                TF_LBI_CLK_RIGHT, TF_LBI_ICON, TF_LBI_STYLE_BTN_BUTTON, TF_LBI_STYLE_SHOWNINTRAY, TF_LBI_TOOLTIP,
                TfLBIClick,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, DestroyMenu, GetSystemMetrics, HICON, MF_CHECKED, MF_SEPARATOR,
                MF_STRING, MF_UNCHECKED, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_VERTICAL, TPMPARAMS,
                TrackPopupMenuEx,
            },
        },
    },
    core::{BOOL, BSTR, ComObject, Error, GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, Result, implement},
};

use super::TextService;
use crate::{
    guard,
    identity::CLSID,
    mode::{self, MODES},
    thread_bound::ThreadBound,
    ui::drawing::{Factories, rgb, taskbar_is_light},
    ui::icon::glyph_icon,
};

const NAME: &str = "uySKK";
const SINK_COOKIE: u32 = 1;
const RELOAD: usize = MODES.len() + 1;
const RELOAD_LABEL: &str = "設定を再読み込み";
const UPDATE: usize = MODES.len() + 2;
const UPDATE_LABEL: &str = "辞書を更新";
const BLACK: u32 = 0x000000;
const WHITE: u32 = 0xffffff;

struct State {
    service: RefCell<Option<ComObject<TextService>>>,
    factories: Rc<Factories>,
    sink: RefCell<Option<ITfLangBarItemSink>>,
}

#[implement(ITfLangBarItemButton, ITfSource, Agile = false)]
pub struct Indicator {
    state: ThreadBound<State>,
}

impl Indicator {
    pub fn new(service: ComObject<TextService>, factories: Rc<Factories>) -> Self {
        Self {
            state: ThreadBound::new(State {
                service: RefCell::new(Some(service)),
                factories,
                sink: RefCell::new(None),
            }),
        }
    }
}

impl Indicator_Impl {
    pub fn refresh(&self) {
        let sink = self.state.get().sink.borrow().clone();
        if let Some(sink) = sink {
            let _ = unsafe { sink.OnUpdate(TF_LBI_ICON | TF_LBI_TOOLTIP) };
        }
    }

    pub fn detach(&self) {
        self.state.get().service.borrow_mut().take();
    }

    fn service(&self) -> Result<ComObject<TextService>> {
        let service = self.state.get().service.borrow().clone();
        service.ok_or(Error::from(E_UNEXPECTED))
    }

    fn mode(&self) -> InputMode {
        self.service().map_or(InputMode::Direct, |service| service.mode())
    }

    fn choose(&self, point: &POINT, area: *const RECT) -> Result<()> {
        let current = self.mode();
        let exclude = unsafe { area.as_ref() }.map(|area| TPMPARAMS {
            cbSize: size_of::<TPMPARAMS>() as u32,
            rcExclude: *area,
        });
        let chosen = unsafe {
            let menu = CreatePopupMenu()?;
            let modes = MODES.into_iter().enumerate().try_for_each(|(index, mode)| {
                let checked = if mode == current { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, MF_STRING | checked, index + 1, &HSTRING::from(mode::name(mode)))
            });
            let filled = modes
                .and_then(|()| AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()))
                .and_then(|()| AppendMenuW(menu, MF_STRING, RELOAD, &HSTRING::from(RELOAD_LABEL)))
                .and_then(|()| AppendMenuW(menu, MF_STRING, UPDATE, &HSTRING::from(UPDATE_LABEL)));
            let chosen = filled.map(|()| {
                TrackPopupMenuEx(
                    menu,
                    (TPM_NONOTIFY | TPM_RETURNCMD | TPM_VERTICAL).0,
                    point.x,
                    point.y,
                    GetFocus(),
                    exclude.as_ref().map(ptr::from_ref),
                )
            });
            let _ = DestroyMenu(menu);
            chosen?
        };
        match chosen.0 {
            0 => Ok(()),
            id => self.OnMenuSelect(id as u32),
        }
    }
}

impl ITfLangBarItem_Impl for Indicator_Impl {
    fn GetInfo(&self, information: *mut TF_LANGBARITEMINFO) -> Result<()> {
        let information = unsafe { information.as_mut() }.ok_or(Error::from(E_POINTER))?;
        let mut description = [0; 32];
        for (unit, slot) in NAME.encode_utf16().zip(&mut description[..31]) {
            *slot = unit;
        }
        *information = TF_LANGBARITEMINFO {
            clsidService: CLSID,
            guidItem: GUID_LBI_INPUTMODE,
            dwStyle: TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_SHOWNINTRAY,
            ulSort: 0,
            szDescription: description,
        };
        Ok(())
    }

    fn GetStatus(&self) -> Result<u32> {
        Ok(0)
    }

    fn Show(&self, _show: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetTooltipString(&self) -> Result<BSTR> {
        guard(|| Ok(BSTR::from(format!("{NAME} - {}", mode::name(self.mode())))))
    }
}

impl ITfLangBarItemButton_Impl for Indicator_Impl {
    fn OnClick(&self, click: TfLBIClick, point: &POINT, area: *const RECT) -> Result<()> {
        guard(|| match click {
            TF_LBI_CLK_LEFT => {
                let service = self.service()?;
                service.switch_mode(mode::toggled(service.mode()), None);
                Ok(())
            }
            TF_LBI_CLK_RIGHT => self.choose(point, area),
            _ => Ok(()),
        })
    }

    fn InitMenu(&self, _menu: Ref<ITfMenu>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn OnMenuSelect(&self, id: u32) -> Result<()> {
        guard(|| {
            if id as usize == RELOAD {
                self.service()?.reload();
            } else if id as usize == UPDATE {
                self.service()?.update_dictionaries();
            } else if let Some(mode) = (id as usize).checked_sub(1).and_then(|index| MODES.get(index)) {
                self.service()?.switch_mode(*mode, None);
            }
            Ok(())
        })
    }

    fn GetIcon(&self) -> Result<HICON> {
        guard(|| {
            let color = rgb(if taskbar_is_light() { BLACK } else { WHITE });
            let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
            glyph_icon(&self.state.get().factories, mode::glyph(self.mode()), size, &color)
        })
    }

    fn GetText(&self) -> Result<BSTR> {
        Ok(BSTR::from(NAME))
    }
}

impl ITfSource_Impl for Indicator_Impl {
    fn AdviseSink(&self, id: *const GUID, sink: Ref<IUnknown>) -> Result<u32> {
        guard(|| {
            if unsafe { id.as_ref() } != Some(&ITfLangBarItemSink::IID) {
                return Err(CONNECT_E_CANNOTCONNECT.into());
            }
            let mut slot = self.state.get().sink.borrow_mut();
            if slot.is_some() {
                return Err(CONNECT_E_ADVISELIMIT.into());
            }
            *slot = Some(sink.ok()?.cast()?);
            Ok(SINK_COOKIE)
        })
    }

    fn UnadviseSink(&self, cookie: u32) -> Result<()> {
        guard(|| {
            let sink = self.state.get().sink.borrow_mut().take_if(|_| cookie == SINK_COOKIE);
            sink.map(drop).ok_or(Error::from(CONNECT_E_NOCONNECTION))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::UI::{
        TextServices::{ITfLangBarItemSink_Impl, ITfThreadMgr},
        WindowsAndMessaging::DestroyIcon,
    };

    use super::*;

    #[implement(ITfLangBarItemSink)]
    struct Updates(AtomicU32);

    impl ITfLangBarItemSink_Impl for Updates_Impl {
        fn OnUpdate(&self, flags: u32) -> Result<()> {
            self.0.fetch_or(flags, Ordering::Relaxed);
            Ok(())
        }
    }

    fn indicator() -> (ComObject<TextService>, ComObject<Indicator>) {
        let service = ComObject::new(TextService::new());
        let factories = Rc::new(Factories::new().unwrap());
        let indicator = ComObject::new(Indicator::new(service.clone(), factories));
        (service, indicator)
    }

    #[test]
    fn the_item_is_the_input_mode_button_of_the_service() {
        let (_, indicator) = indicator();
        let button: ITfLangBarItemButton = indicator.to_interface();
        let mut information = TF_LANGBARITEMINFO::default();
        unsafe { button.GetInfo(&mut information) }.unwrap();
        assert_eq!(information.clsidService, CLSID);
        assert_eq!(information.guidItem, GUID_LBI_INPUTMODE);
        assert_eq!(String::from_utf16_lossy(&information.szDescription[..5]), NAME);
        assert_eq!(information.szDescription[5], 0);
    }

    #[test]
    fn a_left_click_toggles_the_mode_and_the_tooltip_follows() {
        let (service, indicator) = indicator();
        let button: ITfLangBarItemButton = indicator.to_interface();
        let click = || unsafe { button.OnClick(TF_LBI_CLK_LEFT, POINT::default(), ptr::null()) }.unwrap();
        assert_eq!(unsafe { button.GetTooltipString() }.unwrap(), "uySKK - 直接入力");
        click();
        assert_eq!(service.mode(), InputMode::Hiragana);
        assert_eq!(unsafe { button.GetTooltipString() }.unwrap(), "uySKK - ひらがな");
        click();
        assert_eq!(service.mode(), InputMode::Direct);
    }

    #[test]
    fn a_menu_selection_sets_the_mode() {
        let (service, indicator) = indicator();
        let button: ITfLangBarItemButton = indicator.to_interface();
        unsafe { button.OnMenuSelect(2) }.unwrap();
        assert_eq!(service.mode(), InputMode::Katakana);
        unsafe { button.OnMenuSelect(0) }.unwrap();
        unsafe { button.OnMenuSelect(9) }.unwrap();
        assert_eq!(service.mode(), InputMode::Katakana);
    }

    #[test]
    fn one_sink_is_told_about_updates() {
        let (_, indicator) = indicator();
        let source: ITfSource = indicator.to_interface();
        let updates = ComObject::new(Updates(AtomicU32::new(0)));
        let sink: IUnknown = updates.to_interface();
        let advise = |id: &GUID| unsafe { source.AdviseSink(id, &sink) };
        assert_eq!(advise(&ITfThreadMgr::IID).unwrap_err().code(), CONNECT_E_CANNOTCONNECT);
        let cookie = advise(&ITfLangBarItemSink::IID).unwrap();
        assert_eq!(
            advise(&ITfLangBarItemSink::IID).unwrap_err().code(),
            CONNECT_E_ADVISELIMIT
        );
        indicator.refresh();
        assert_eq!(updates.0.load(Ordering::Relaxed), TF_LBI_ICON | TF_LBI_TOOLTIP);
        let unadvise = |cookie: u32| unsafe { source.UnadviseSink(cookie) };
        assert_eq!(unadvise(cookie + 1).unwrap_err().code(), CONNECT_E_NOCONNECTION);
        unadvise(cookie).unwrap();
        assert_eq!(unadvise(cookie).unwrap_err().code(), CONNECT_E_NOCONNECTION);
    }

    #[test]
    fn the_icon_is_drawn_and_a_detached_item_shows_direct_mode() {
        let (service, indicator) = indicator();
        let button: ITfLangBarItemButton = indicator.to_interface();
        service.switch_mode(InputMode::Hiragana, None);
        let icon = unsafe { button.GetIcon() }.unwrap();
        unsafe { DestroyIcon(icon) }.unwrap();
        indicator.detach();
        assert_eq!(unsafe { button.GetTooltipString() }.unwrap(), "uySKK - 直接入力");
    }
}
