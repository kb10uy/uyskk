use windows::core::GUID;

pub const CLSID: GUID = GUID::from_u128(if cfg!(debug_assertions) {
    0xb4d2af65_3661_4664_95bf_449c2871969f
} else {
    0xce519743_66dc_4ee2_9eb7_f1ed28d7b516
});
