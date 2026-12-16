//! COM set-up shared by the collectors.

/// Keeps COM's multithreaded apartment alive for the life of the process.
///
/// Without this, the last thread to call `CoUninitialize` tears the apartment down, which
/// unloads libraries COM loaded (such as `urlmon.dll`, loaded when reading a shortcut) while
/// other threads are still using them. That crashed the process with an access violation.
pub fn keep_apartment_alive() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::CoIncrementMTAUsage;
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // SAFETY: takes no input. The returned cookie is deliberately never released,
            // so the apartment lasts until the process exits.
            if let Err(e) = unsafe { CoIncrementMTAUsage() } {
                log::warn!("COM apartment could not be kept alive: {e}");
            }
        });
    }
}
