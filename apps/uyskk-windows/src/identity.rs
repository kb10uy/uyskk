use windows::core::GUID;

pub const CLSID: GUID = GUID::from_u128(if cfg!(debug_assertions) {
    0xb4d2af65_3661_4664_95bf_449c2871969f
} else {
    0xce519743_66dc_4ee2_9eb7_f1ed28d7b516
});

pub const PROFILE: GUID = GUID::from_u128(if cfg!(debug_assertions) {
    0x638056be_ac53_4891_bf12_d5ac83f0dcce
} else {
    0xc02119fe_8f50_44e8_aded_e8fd1bfd1ef2
});

pub const DESCRIPTION: &str = if cfg!(debug_assertions) { "uySKK (dev)" } else { "uySKK" };
