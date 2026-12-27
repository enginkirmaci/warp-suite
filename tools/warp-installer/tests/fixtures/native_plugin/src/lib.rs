//! Test-only native plugin fixture. The Installer builds this cdylib to verify
//! native plugin packaging; it is not a product plugin and exports no ABI.

pub fn fixture_marker() -> u32 {
    1
}
