//! Graphics backend default: DirectX 12 on Windows unless `WGPU_BACKEND` is set.

use std::ffi::OsStr;

/// Environment variable `wgpu` reads to choose its backends.
pub const BACKEND_ENV: &str = "WGPU_BACKEND";

/// Backend value Calibr applies on `os`, or `None` to leave the choice to `wgpu`.
#[must_use]
pub fn default_backend(os: &str, user_value: Option<&OsStr>) -> Option<&'static str> {
    (os == "windows" && user_value.is_none()).then_some("dx12")
}

/// [`default_backend`] for the running system and environment.
#[must_use]
pub fn current_default_backend() -> Option<&'static str> {
    default_backend(
        std::env::consts::OS,
        std::env::var_os(BACKEND_ENV).as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_without_a_choice_uses_dx12() {
        assert_eq!(default_backend("windows", None), Some("dx12"));
    }

    #[test]
    fn a_user_choice_and_other_systems_are_left_alone() {
        assert_eq!(default_backend("windows", Some(OsStr::new("vulkan"))), None);
        assert_eq!(default_backend("linux", None), None);
        assert_eq!(default_backend("macos", None), None);
    }
}
